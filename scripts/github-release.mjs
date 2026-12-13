import { createHash } from "node:crypto"
import { createReadStream } from "node:fs"
import { chmod, cp, lstat, mkdir, mkdtemp, readFile, readdir, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { nativePackage, nativePackages, run, runtimeTargets } from "./native-packages.mjs"

const repository = resolve(import.meta.dirname, "..")
const archiveFiles = ["terma", "LICENSE", "THIRD_PARTY_LICENSES.md"]
const packageSet = [
  { target: "test", name: "@reyamira/terma-test" },
  { target: "cli", name: "@reyamira/terma" },
  { target: "opentui", name: "@reyamira/terma-opentui" },
  ...nativePackages,
]

async function packageVersion() {
  const directories = (await readdir(join(repository, "packages"), { withFileTypes: true }))
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort()
  const expected = packageSet.map((entry) => entry.target).sort()
  if (JSON.stringify(directories) !== JSON.stringify(expected)) {
    throw new Error(`unsupported release package directories: ${directories.join(", ")}`)
  }
  const manifests = await Promise.all(packageSet.map(async ({ target, name }) => {
    const manifest = JSON.parse(await readFile(join(repository, "packages", target, "package.json"), "utf8"))
    if (manifest.name !== name) {
      throw new Error(`unsupported release package identity ${manifest.name}; expected ${name}`)
    }
    if (manifest.repository?.url !== "git+https://github.com/reyamira/terma.git" ||
        manifest.repository.directory !== `packages/${target}`) {
      throw new Error(`expected ${name} to point to packages/${target} in reyamira/terma`)
    }
    return manifest
  }))
  const version = manifests[0].version
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+(?:-[\w.-]+)?(?:\+[\w.-]+)?$/.test(version)) {
    throw new Error(`unsupported release version ${version}`)
  }
  if (manifests.some((manifest) => manifest.version !== version)) {
    throw new Error("release package versions must match")
  }
  const expectedDependencies = nativePackages.map(({ name }) => [name, version]).sort()
  for (const manifest of manifests.filter(({ name }) => name === "@reyamira/terma-test" || name === "@reyamira/terma")) {
    const dependencies = Object.entries(manifest.optionalDependencies ?? {}).sort()
    if (JSON.stringify(dependencies) !== JSON.stringify(expectedDependencies)) {
      throw new Error(`${manifest.name} must depend on exactly the four native packages at the release version`)
    }
  }
  return version
}

async function preflight(version) {
  const metadata = JSON.parse(run("cargo", ["metadata", "--locked", "--no-deps", "--format-version", "1"], repository))
  const cargo = metadata.packages.find((entry) => entry.manifest_path === join(repository, "Cargo.toml"))
  if (metadata.workspace_members.length !== 1 || metadata.packages.length !== 1 || cargo?.name !== "reyamira-terma") {
    throw new Error("unsupported Cargo release package set; expected only reyamira-terma")
  }
  if (cargo.repository !== "https://github.com/reyamira/terma") {
    throw new Error("expected the Cargo repository to be reyamira/terma")
  }
  if (cargo.version !== version) throw new Error(`Cargo ${cargo.version} does not match npm ${version}`)
  for (const kind of ["bin", "lib"]) {
    const targets = cargo.targets.filter((target) => target.kind.includes(kind))
    if (targets.length !== 1 || targets[0].name !== "terma") {
      throw new Error(`expected exactly one Cargo ${kind} target named terma`)
    }
  }
  console.log(`validated release package set at version ${version}`)
}

function archiveName(target, version) {
  return `terma-v${version}-${target}.tar.gz`
}

async function digest(path) {
  const hash = createHash("sha256")
  for await (const chunk of createReadStream(path)) hash.update(chunk)
  return hash.digest("hex")
}

function validateVersion(binary, version) {
  const actual = run(binary, ["--version"], repository).trim()
  if (actual !== `terma ${version}`) {
    throw new Error(`expected terma ${version}; executable reported ${JSON.stringify(actual)}`)
  }
}

async function validateArchive(archive, binary, version) {
  const entries = run("tar", ["-tzf", archive], repository).trim().split("\n").sort()
  if (JSON.stringify(entries) !== JSON.stringify([...archiveFiles].sort())) {
    throw new Error(`unexpected standalone archive contents in ${archive}: ${entries.join(", ")}`)
  }
  const extracted = await mkdtemp(join(tmpdir(), "terma-standalone-validation-"))
  try {
    // Check the archived permissions, not the caller's umask.
    run("tar", ["-xpzf", archive, "-C", extracted], repository)
    for (const file of archiveFiles) {
      const info = await lstat(join(extracted, file))
      if (!info.isFile()) throw new Error(`${file} must be a regular file in ${archive}`)
      if (file === "terma") {
        if ((info.mode & 0o111) !== 0o111) throw new Error(`terma must be executable in ${archive}`)
      } else if (!(await readFile(join(extracted, file))).equals(await readFile(join(repository, file)))) {
        throw new Error(`${file} in ${archive} does not match the repository license`)
      }
    }
    const executable = join(extracted, "terma")
    if (await digest(executable) !== await digest(binary)) {
      throw new Error(`terma in ${archive} does not match the validated build`)
    }
    validateVersion(executable, version)
  } finally {
    await rm(extracted, { recursive: true, force: true })
  }
}

async function packArchive(target, binary, output, version) {
  nativePackage(target)
  const host = runtimeTargets[`${process.platform}-${process.arch}`]
  if (target !== host) throw new Error(`cannot validate ${target} on native host ${host ?? "unsupported"}`)
  validateVersion(binary, version)
  const staging = await mkdtemp(join(tmpdir(), `terma-${target}-standalone-`))
  const archive = join(output, archiveName(target, version))
  try {
    await mkdir(output, { recursive: true })
    for (const file of archiveFiles) {
      await cp(file === "terma" ? binary : join(repository, file), join(staging, file))
    }
    await chmod(join(staging, "terma"), 0o755)
    run("tar", ["-czf", archive, "-C", staging, ...archiveFiles], repository)
    await validateArchive(archive, binary, version)
    console.log(archive)
  } finally {
    await rm(staging, { recursive: true, force: true })
  }
}

async function checkSet(directory, version) {
  const files = await readdir(directory)
  const expected = nativePackages.map(({ target }) => archiveName(target, version)).sort()
  if (JSON.stringify(files.sort()) !== JSON.stringify(expected)) {
    throw new Error(`expected exactly the four standalone archives in ${directory}`)
  }
  for (const file of files) {
    if (!(await lstat(join(directory, file))).isFile()) throw new Error(`${file} must be a regular archive`)
  }
  console.log(`validated four standalone archives at version ${version}`)
}

const [command, ...args] = process.argv.slice(2)
const version = await packageVersion()
if (command === "preflight" && args.length === 0) {
  await preflight(version)
} else if (command === "pack" && args.length === 3) {
  await packArchive(args[0], resolve(args[1]), resolve(args[2]), version)
} else if (command === "check-set" && args.length === 1) {
  await checkSet(resolve(args[0]), version)
} else {
  throw new Error("usage: node scripts/github-release.mjs preflight | pack TARGET BINARY OUTPUT_DIRECTORY | check-set DIRECTORY")
}
