import { mkdir, mkdtemp, readdir, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { basename, join, resolve } from "node:path"
import { spawnSync } from "node:child_process"

const input = resolve(process.argv[2] ?? "npm-artifacts")
const files = await readdir(input)
const matches = files.filter(
  (file) => file.startsWith("reyamira-terma-opentui-") && file.endsWith(".tgz"),
)
if (matches.length !== 1) {
  throw new Error(`expected one OpenTUI adapter tarball in ${input}, found ${matches.length}`)
}
const tarball = join(input, matches[0])
const manifest = JSON.parse(run("tar", ["-xOf", tarball, "package/package.json"]))
if (manifest.name !== "@reyamira/terma-opentui") {
  throw new Error(`unexpected OpenTUI adapter package name ${manifest.name}`)
}

const temp = await mkdtemp(join(tmpdir(), "terma-opentui-validation-"))
try {
  const versions = ["0.4.1", "0.4.5", "0.9.17"]
  for (const opentuiVersion of versions) {
    const consumer = join(temp, `opentui-${opentuiVersion}`)
    await mkdir(consumer, { recursive: true })
    await writeFile(
      join(consumer, "package.json"),
      `${JSON.stringify(
        {
          private: true,
          type: "module",
          dependencies: {
            "@reyamira/terma-opentui": `file:${tarball}`,
            "@opentui/core": opentuiVersion,
            "@types/node": manifest.devDependencies["@types/node"],
            typescript: manifest.devDependencies.typescript,
          },
        },
        null,
        2,
      )}\n`,
    )
    await writeFile(
      join(consumer, "tsconfig.json"),
      `${JSON.stringify(
        {
          compilerOptions: {
            strict: true,
            noEmit: true,
            target: "ESNext",
            module: "NodeNext",
            moduleResolution: "NodeNext",
            skipLibCheck: true,
            types: ["node"],
          },
          include: ["consumer.ts"],
        },
        null,
        2,
      )}\n`,
    )
    await writeFile(
      join(consumer, "consumer.ts"),
      `import { BoxRenderable } from "@opentui/core"
import { createTestRenderer } from "@opentui/core/testing"
import { provideTerma, semanticSnapshot } from "@reyamira/terma-opentui"
const { renderer, renderOnce } = await createTestRenderer({ width: 20, height: 5 })
const provider = provideTerma(renderer, { application: { name: "consumer" } })
try {
  renderer.root.add(new BoxRenderable(renderer, { id: "submit", width: 8, height: 2, onMouseDown() {} }))
  await renderOnce()
  const [button] = semanticSnapshot(renderer).nodes
  if (button?.id !== "submit" || button.role !== "button") throw new Error("Missing semantic button")
} finally {
  provider.close()
  renderer.destroy()
}
`,
    )
    await writeFile(
      join(consumer, "consumer.mjs"),
      `import { elements, provideTerma, semanticSnapshot } from "@reyamira/terma-opentui"\nfor (const value of [elements, provideTerma, semanticSnapshot]) {\n  if (typeof value !== "function") throw new Error("missing OpenTUI adapter export")\n}\n`,
    )
    run("npm", ["install", "--ignore-scripts"], consumer)
    run("npm", ["exec", "--", "tsc", "--noEmit"], consumer)
    run("bun", ["consumer.ts"], consumer)
    run("node", ["consumer.mjs"], consumer)
  }
  console.log(`validated ${basename(tarball)} with OpenTUI ${versions.join(", ")} consumers`)
} finally {
  await rm(temp, { recursive: true, force: true })
}

function run(command, args, cwd) {
  const result = spawnSync(command, args, { cwd, encoding: "utf8", stdio: "pipe" })
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed:\n${result.stdout}\n${result.stderr}`)
  }
  return result.stdout
}
