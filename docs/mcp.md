# MCP server

`oxbasic mcp` runs OxidizedBASIC as a Model Context Protocol (MCP) server. An
MCP client starts it as a child process and calls its tools to parse and run
BASIC programs, or to read form layouts.

## Configure a client

The server talks over stdio, so a client needs the path to the `oxbasic`
binary and the `mcp` argument. Use an absolute path, since clients do not
always share your shell's `PATH`.

If you installed the app into `/Applications`, the server is the `oxbasic`
executable inside the bundle:

> The `mcp` command is only in builds made after it was added. If
> `OxidizedBASIC --version` or the `mcp` check below prints usage text instead
> of a JSON reply, reinstall the app from the current build with
> `./scripts/make_app.sh`, then copy `dist/OxidizedBASIC.app` to `/Applications`.

```
/Applications/OxidizedBASIC.app/Contents/MacOS/OxidizedBASIC
```

Add a server entry to your client's MCP configuration. For clients that use the
common `mcpServers` JSON format:

```json
{
  "mcpServers": {
    "oxbasic": {
      "command": "/Applications/OxidizedBASIC.app/Contents/MacOS/OxidizedBASIC",
      "args": ["mcp"]
    }
  }
}
```

Restart the client after editing its configuration so it starts the server.

If you built from source instead, use the binary in `target/release`:

```sh
cargo build --release -p oxbasic_ide
# then use /absolute/path/to/OxidizedBASIC/target/release/oxbasic as the command
```

### Checking the connection

You can confirm the server responds before configuring a client, by piping a
single request into it:

```sh
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' \
  | /Applications/OxidizedBASIC.app/Contents/MacOS/OxidizedBASIC mcp
```

It replies with one JSON line that includes `"protocolVersion":"2025-06-18"`
and `"serverInfo":{"name":"oxbasic",...}`.

## Protocol

- **Transport:** stdio. The server reads one JSON-RPC 2.0 message per line on
  stdin and writes one reply per line on stdout. Logs go to stderr.
- **Protocol version:** `2025-06-18`.
- **Methods:**
  - `initialize`: returns the protocol version, the `tools` capability and the
    server name and version.
  - `tools/list`: returns the three tools below with their input schemas.
  - `tools/call`: runs one tool by name with its `arguments`.
- **Notifications:** a message with no `id` (for example
  `notifications/initialized`) gets no reply.
- **Errors:** malformed JSON gets a `-32700` parse error. An unknown method gets
  `-32601`. A failing tool call is not a protocol error: it returns a result
  with `"isError": true`, so the client sees the message in the tool output.

## Tools

The tools are headless, as `oxbasic run` is. None of them opens a window.

### `run_program`

Runs a BASIC program and returns what it printed.

- **Argument:** `source` (string, required): the BASIC source code.
- **Result:** the program's output as text.
- **Errors:** a parse error, or a runtime error. A runtime error is returned
  as an error result that includes the output printed before the error, so
  the client sees how far the program got.
- **Forms:** a program that refers to a form control (for example
  `Label1.Caption = "x"`) reports the same error `oxbasic run` gives, because
  no form is bound.

### `check_program`

Checks whether a program parses, without running it.

- **Argument:** `source` (string, required).
- **Result:** `valid` when the program parses.
- **Errors:** the parse error, with its line, as an error result.

### `inspect_form`

Reads a `.oxform` form layout and lists the form.

- **Argument:** `layout` (string, required): the contents of the `.oxform`
  file, as JSON text. The server does not read the file from disk.
- **Result:** the form's name and size, then one line per control with its
  name and kind.
- **Errors:** a layout that is not a valid form, as an error result.

## Safety

`run_program` runs code on this machine, with the same file access as
`oxbasic run`. A program can read and write files the server's user can
reach, as `Open … For Output` does.

Connect only a client you trust, and keep a person in the loop for each call
the client makes.

## Limitations

- **Stdio only.** The server does not offer the HTTP transport, so a client
  must start it locally.
- **No forms or windows.** Tools never open a window or run a form's event
  handlers.
- **No resources or prompts.** The server offers only tools.