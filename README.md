# `harper-mcp`

**A native Rust Model Context Protocol (MCP) server that embeds Automattic's [`harper-core`](https://github.com/Automattic/harper) English grammar and spell-checking engine directly in-process over `stdio`.**

Instead of shelling out to `harper-cli` on every request or bouncing prose through cloud grammar APIs, `harper-mcp` compiles the curated `FstDictionary`, Brill POS tagger, and full `LintGroup` rule suite into a single **21.85 MiB** native binary exposing structured JSON tools to AI agents and workflow orchestrators.

---

## Why In-Process Rust (`harper-core` + `rmcp`)?

```mermaid
flowchart LR
    Agent["AI Agent / IDE / Langflow"] <-->|"MCP JSON-RPC 2.0 (stdio)"| Server["harper-mcp (rmcp v3.12)"]
    Server --> Engine["HarperEngine (In-Process)"]
    Engine --> Dict["MergedDictionary"]
    Dict --> FST["Cached FstDictionary::curated()"]
    Dict --> WS["MutableDictionary (.harper-dictionary.txt)"]
    Engine --> Parsers["Markdown / PlainEnglish Parsers"]
    Engine --> Linter["LintGroup::new_curated(dialect)"]
```

- **Zero subprocess overhead**: The curated finite-state transducer (FST) dictionary is loaded once inside the server process.
- **100% offline and private**: No network calls, API keys, or cloud telemetry; all linting runs locally on your CPU.
- **AST-aware Markdown parsing**: Automatically skips fenced code blocks and inline code spans while linting prose, headings, and documentation.
- **Structured MCP outputs**: Powered by [`rmcp`](https://crates.io/crates/rmcp) (`v3.12`) with `schemars` input/output schemas and dual `structuredContent` + JSON `text` responses.
- **Upward `.harper-dictionary.txt` discovery**: Walks ancestor directories from target files (or CWD) to merge project vocabulary dynamically.

---

## Exposed MCP Tools

| Tool | Description | Read-Only |
|---|---|---|
| `lint_text` | Lint raw Markdown or plain-text snippets with dialect, custom dictionary, and ad-hoc `extra_words` support. | Yes |
| `lint_file` | Read and lint a local file, inferring Markdown mode from `.md` / `.markdown` / `.mdx` extensions and auto-discovering `.harper-dictionary.txt`. | Yes |
| `apply_safe_fixes` | Apply non-overlapping Harper suggestions in reverse span order (`single-suggestion` lints by default, or top suggestion with `auto_apply_first: true`) and report remaining issues. | Yes (returns transformed text) |
| `check_words` | Check whether candidate terms exist in Harper's curated lexicon or the active workspace dictionary. | Yes |
| `add_dictionary_words` | Append new domain terms to `.harper-dictionary.txt` while preserving `#` header comments, deduplicating, and sorting alphabetically. | No |

Supported dialects (`dialect` argument): `American` (`us`), `British` (`uk`, `gb`), `Australian` (`au`), `Canadian` (`ca`), `Indian` (`in`).

---

## Measured Characteristics (Windows 11 ARM64)

- **Core engine**: `harper-core v3.2.0`
- **MCP SDK**: `rmcp v3.12.1` (stdio transport)
- **Release binary (`target/release/harper-mcp.exe`)**: `22,906,368` bytes (~21.85 MiB, self-contained including embedded curated dictionary)
- **Observed `lint_text` duration** (`"This is a example sentence."`): `95.6 ms` reported `elapsed_ms`
- **Observed `lint_file` duration** (`README.md` with workspace `.harper-dictionary.txt` discovery): `916.57 ms` reported `elapsed_ms`

---

## Building from Source

### Standard Rust Toolchain (Linux / macOS / Windows x64 with MSVC)

```bash
git clone https://github.com/potnoddle/harper-mcp.git
cd harper-mcp
cargo test
cargo build --release
cargo install --path .
```

### Windows ARM64 without Visual Studio Build Tools (`clangarm64` + `gnullvm`)

If Visual Studio Build Tools (`link.exe`) is not installed, pair Rust's `stable-aarch64-pc-windows-gnullvm` toolchain with MSYS2 `clangarm64`:

```powershell
$env:PATH = "C:\msys64\clangarm64\bin;$env:PATH"
cargo +stable-aarch64-pc-windows-gnullvm test
cargo +stable-aarch64-pc-windows-gnullvm build --release
```

---

## Docker MCP Container

`harper-mcp` builds as a multi-stage `debian:bookworm-slim` container running as a non-root user (`mcp`) with zero runtime dependencies and supports **both** standard `stdio` MCP and persistent **Streamable HTTP** sidecar mode (`--http`).

- **Measured Linux ARM64 Image Size**: `168MB` (`harper-mcp:latest`)
- **Multi-Arch Registry Image** (published by [docker.yml](.github/workflows/docker.yml)): `ghcr.io/potnoddle/harper-mcp:latest` (`linux/amd64`, `linux/arm64`)

### 1. Build Locally

```bash
docker build -t harper-mcp:latest .
```

### 2. Air-Gapped `stdio` MCP (`--network=none`)

Because Harper's dictionary and POS tagger are embedded directly inside the compiled binary, `lint_text`, `apply_safe_fixes`, and `check_words` run completely offline with networking disabled:

```bash
docker run -i --rm --network=none harper-mcp:latest
```

To let `lint_file` and `add_dictionary_words` read your Markdown files and auto-discover `.harper-dictionary.txt`, bind-mount your project to `/workspace`:

```bash
docker run -i --rm -v /path/to/your/project:/workspace harper-mcp:latest
```

### 3. Docker MCP Toolkit Catalog

Register the server with Docker MCP Toolkit using [docker-mcp-catalog.yaml](docker-mcp-catalog.yaml):

```bash
docker mcp catalog import ./docker-mcp-catalog.yaml
```

### 4. Streamable HTTP Sidecar Mode (`--http`)

Pass `--http 0.0.0.0:8080` (or set `HARPER_MCP_HTTP=0.0.0.0:8080`) to expose:

- `POST /mcp` / `GET /mcp` — MCP Streamable HTTP endpoint (`rmcp` `StreamableHttpService`)
- `GET /health` — JSON health check (`{"status":"ok","service":"harper-mcp","version":"0.1.0"}`)

```bash
docker run -d --name harper-mcp -p 8080:8080 -v "$PWD:/workspace" harper-mcp:latest --http 0.0.0.0:8080
```

See [docker-compose.example.yml](docker-compose.example.yml) for a ready-to-use Compose service definition alongside Langflow.

---

## Client Configuration

### Claude Desktop / Cursor / Antigravity (`mcpServers`)

```json
{
  "mcpServers": {
    "harper": {
      "command": "harper-mcp",
      "args": []
    }
  }
}
```

Or point directly to the compiled binary:

```json
{
  "mcpServers": {
    "harper": {
      "command": "C:\\Projects\\harper-mcp\\target\\release\\harper-mcp.exe",
      "args": []
    }
  }
}
```

### Langflow (`MCPClientComponent`)

- **Transport Protocol**: `stdio`
- **Executable / Command**: `harper-mcp` (or full path to `harper-mcp`)
- **Arguments**: `[]`

---

## Example JSON-RPC `tools/call` Payload

Request:

```json
{
  "jsonrpc": "2.0",
  "id": 3,
  "method": "tools/call",
  "params": {
    "name": "lint_text",
    "arguments": {
      "text": "This is a example sentence.",
      "dialect": "American",
      "markdown": true
    }
  }
}
```

Returned report structure (`content[0].text` and `structuredContent`):

```json
{
  "file_path": null,
  "dialect": "American",
  "markdown": true,
  "workspace_dict_path": null,
  "has_issues": true,
  "issues_count": 1,
  "elapsed_ms": 95.6,
  "lints": [
    {
      "rule": "AnA",
      "kind": "Miscellaneous",
      "line": 1,
      "column": 9,
      "char_start": 8,
      "char_end": 9,
      "matched_text": "a",
      "message": "Use `an` instead of `a` here.",
      "suggestions": ["Replace with: “an”"],
      "priority": 31
    }
  ]
}
```

---

## Testing & Verification

```bash
# Unit tests (5 tests covering AnA lints, extra_words, Markdown code fences, auto-fix, dictionary curation)
# + stdio end-to-end JSON-RPC integration test (tests/mcp_stdio.rs)
cargo test

# Strict linting
cargo clippy --all-targets -- -D warnings
```

---

## License

MIT — see [LICENSE](LICENSE).
