# @reyamira/terma

Run the native [Terma](https://github.com/reyamira/terma) terminal CLI and MCP server without compiling Rust or installing Zig.

The launcher requires Node.js 22.x from 22.15.0, or Node.js 23.11.0 or later. It supports macOS and GNU/Linux (glibc) on arm64 and x64. Keep npm optional dependencies enabled so npm installs the matching binary.

## Run Terma

```sh
npm install -g @reyamira/terma
terma --version
terma show -- printf 'Terma is ready\n'
```

To run a single command without a global install, use `npx @reyamira/terma --version`.

## Connect an MCP client

For a global install, use `terma` as the command and `mcp` as its argument. To use npx instead, pin the version in your client configuration:

```json
{
  "mcpServers": {
    "terma": {
      "command": "npx",
      "args": ["--yes", "@reyamira/terma@0.7.1", "mcp"]
    }
  }
}
```

Use only trusted clients. They can start and restart commands with your account permissions.

[Installation guide](https://github.com/reyamira/terma/blob/main/docs/install.md) · [MCP guide](https://github.com/reyamira/terma/blob/main/docs/mcp.md)
