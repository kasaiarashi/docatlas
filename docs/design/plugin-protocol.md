# Extractor plugin protocol

A plugin is a program that reads the sources of one language and prints symbols as JSON. It can be written in any language. Protocol version: **1**.

```toml
[[plugin]]
language = "lua"
command = ["lua", "plugins/extract.lua"]
timeout_seconds = 60

[plugin.options]
doc_prefix = "---"

[[source]]
language = "lua"
root = "scripts"
include = ["**/*.lua"]
```

A `[[source]]` whose language has a `[[plugin]]` goes to the plugin. A plugin wins over a built-in extractor of the same language. A language with neither is an error that names both ways to fix it.

## Call

1. docatlas starts `command` once for each plugin that has configured sources, with the argument `extract` added. No shell is used, so there is no quoting and no expansion.
2. The working folder is the folder of `docatlas.toml`. A program name with a `/` (or `\` on Windows) is relative to it (absolute paths stay as written). A name without a path separator comes from `PATH`. On Windows, `.cmd` and `.bat` batch scripts are rejected with an error because docatlas starts plugins without a shell; invoke the executable or interpreter directly (for example `["python", "plugin.py"]`).
3. docatlas writes one JSON request to stdin and closes it. File names go through stdin and not through arguments, because Windows limits the length of a command line.
4. The plugin writes one JSON response to stdout and nothing else. UTF-8 without BOM.
5. stderr is for people. docatlas passes it on.
6. The plugin writes no files and does not depend on the order of the request.

docatlas writes stdin and reads stdout and stderr at the same time, or a full pipe would block both programs.

### Request

```json
{
  "protocol_version": 1,
  "language": "lua",
  "options": { "doc_prefix": "---" },
  "files": [
    { "path": "scripts/door.lua", "header": "door.lua", "module": "scripts" }
  ]
}
```

`files` is sorted by `path`. `path` is relative to the working folder. `header` is relative to the source root.

### Response

```json
{
  "protocol_version": 1,
  "files": [{ "path": "scripts/door.lua", "imports": [{ "target": "lib.timer" }] }],
  "symbols": [
    {
      "id": "door.open(_, _)",
      "kind": "function",
      "name": "open",
      "qualified_name": "door.open",
      "source": { "file": "scripts/door.lua", "line": 12 },
      "signature": "function door.open(actor, speed)",
      "comment": "Opens the door.",
      "parameters": [{ "name": "actor", "type": "_" }, { "name": "speed", "type": "_" }]
    }
  ],
  "diagnostics": [
    { "severity": "warning", "file": "scripts/door.lua", "line": 40, "message": "unknown tag @foo" }
  ]
}
```

- `symbols` have the format of [symbol-index.md](symbol-index.md). They can be in any order and can repeat a name. docatlas merges and sorts them.
- Required: `id`, `kind`, `name`, `qualified_name`, `source`, `signature`.
- docatlas fills these in when they are missing: `language` (of the request), `module` and `header` (of the file), `audience` (of the source and its overrides, or of the enclosing type for a member; a source override with `force = true` always overrides the symbol's audience), `access` (`public`).
- A free function has the kind `function` at the top level. docatlas makes the function groups.
- `files` and `diagnostics` are optional. `severity` is `warning` or `error`. An `error` is printed, and the exit code of docatlas is 1.

## Exit codes and limits

| Case | Result |
| --- | --- |
| Exit code 0 and a valid response | The symbols are used. |
| Exit code 3 | The plugin does not support `protocol_version`. docatlas says so. |
| Another exit code | Error with the code and the last lines of stderr. stdout is ignored. |
| No exit after `timeout_seconds` | docatlas stops the process. Error. |
| stdout above 256 MiB | docatlas stops the process. Error. |
| Invalid JSON, an unknown kind or audience, an invalid id, a file that was not in the request | Error with the plugin, the symbol and the reason. |

One error stops `docatlas index`, and the old symbol index stays. A partial index would turn notes into orphans.

## Versions

The request has the version that docatlas speaks. A plugin that knows only another version exits with 3. The response repeats the version that it used. New optional keys do not raise the version, so both sides ignore unknown keys.

`<command> describe` is optional. It prints `{"protocol_versions": [1], "name": "...", "languages": ["lua"]}` for a person who looks for an error. docatlas does not need it.

## Security

A plugin is a program with the rights of the user. Only `docatlas index` and `docatlas generate` start plugins. The agent commands (`map`, `search`, `get`, `links`, `check`, `serve`) and `build` never do, so a query in an unknown repository runs no code from it.

## Example: Lua (pseudo-code)

```lua
local json = require("json")
if arg[1] ~= "extract" then os.exit(2) end
local request = json.decode(io.read("a"))
if request.protocol_version ~= 1 then os.exit(3) end

local symbols = {}
for _, file in ipairs(request.files) do
  local comment, line_number = {}, 0
  for line in io.lines(file.path) do
    line_number = line_number + 1
    local text = line:match("^%-%-%-%s?(.*)")
    local name, arguments = line:match("^function%s+([%w_.]+)%((.-)%)")
    if text then
      comment[#comment + 1] = text
    else
      if name then
        local parameters, types = {}, {}
        for p in arguments:gmatch("[%w_.]+") do
          parameters[#parameters + 1] = { name = p, type = "_" }
          types[#types + 1] = "_"
        end
        symbols[#symbols + 1] = {
          id = name .. "(" .. table.concat(types, ", ") .. ")",
          kind = "function",
          name = name:match("[%w_]+$"),
          qualified_name = name,
          source = { file = file.path, line = line_number },
          signature = line,
          comment = table.concat(comment, "\n"),
          parameters = parameters,
        }
      end
      comment = {}
    end
  end
end
io.write(json.encode({ protocol_version = 1, symbols = symbols }))
```

An empty Lua table can encode as `{}`. docatlas needs `[]` for `parameters`, so leave an empty list out.

## `docatlas index --plugin`

`docatlas index --plugin <language>` runs only the sources of this plugin and prints its symbols to stdout, or to `--out`. It never writes the file of `[index] out`, because a partial index would turn notes into orphans. It is for the author of a plugin.
