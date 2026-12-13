import { mkdtemp, readFile, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { spawnSync } from "node:child_process"
import { fileURLToPath } from "node:url"
import { pack } from "../../../scripts/native-packages.mjs"

const directory = fileURLToPath(new URL("..", import.meta.url))
const manifest = JSON.parse(await readFile(join(directory, "package.json"), "utf8"))
const terma = JSON.parse(
  await readFile(new URL("../../test/package.json", import.meta.url), "utf8"),
)
const check = process.argv.includes("--check")

if (manifest.version !== terma.version) {
  throw new Error(
    `${manifest.name} is ${manifest.version}, but ${terma.name} is ${terma.version}; prepare the aligned release versions before publishing`,
  )
}

if (check) {
  const output = await mkdtemp(join(tmpdir(), "terma-opentui-pack-"))
  try {
    pack(directory, output)
    run(process.execPath, ["../../scripts/validate-opentui-package.mjs", output])
  } finally {
    await rm(output, { recursive: true, force: true })
  }
} else if (isPublished(manifest.name, manifest.version)) {
  console.log(`skipping already published ${manifest.name}@${manifest.version}`)
} else {
  run("npm", ["publish", "--access", "public", "--provenance"])
}

function isPublished(name, version) {
  const result = spawnSync("npm", ["view", `${name}@${version}`, "version", "--json"], {
    encoding: "utf8",
  })
  if (result.status !== 0) return false
  const published = JSON.parse(result.stdout)
  const versions = Array.isArray(published) ? published : [published]
  if (!versions.includes(version)) {
    throw new Error(`npm returned unexpected version for ${name}@${version}: ${published}`)
  }
  return true
}

function run(command, args) {
  const result = spawnSync(command, args, { cwd: directory, stdio: "inherit" })
  if (result.status !== 0) throw new Error(`${command} ${args.join(" ")} failed`)
}
