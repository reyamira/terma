#!/usr/bin/env node
import { accessSync, constants } from "node:fs"
import { createRequire } from "node:module"

const { platform, arch } = process
if (!["darwin", "linux"].includes(platform) || !["arm64", "x64"].includes(arch)) {
  console.error(`terma: no native build for ${platform}-${arch}. Use macOS or GNU/Linux on arm64 or x64.`)
  process.exit(1)
}
if (typeof process.execve !== "function") {
  console.error("terma: the npm launcher requires Node.js 22.15.x or later in 22.x, or 23.11.0 or later.")
  process.exit(1)
}

const native = `@reyamira/terma-${platform}-${arch}${platform === "linux" ? "-gnu" : ""}`
let binary
try {
  binary = createRequire(import.meta.url).resolve(`${native}/bin/terma`)
  accessSync(binary, constants.X_OK)
} catch (error) {
  if (error.code !== "MODULE_NOT_FOUND" && error.code !== "EACCES") throw error
  console.error(`terma: cannot run ${native}. Reinstall @reyamira/terma with --include=optional. Linux requires glibc.`)
  process.exit(1)
}

// Replace Node so terminal signals and MCP stdio belong to Terma itself.
process.execve(binary, [binary, ...process.argv.slice(2)])
