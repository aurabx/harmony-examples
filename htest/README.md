# htest

htest runs the example pipelines under `pipelines/`. Each pipeline with a `test.toml` is runnable. See the doc comments in `src/config.rs` for every `test.toml` field.

## Commands

Run these from the repository root, or pass `--examples-dir`.

| Command | What it does |
|---|---|
| `htest run <id>` | Run one pipeline's tests. |
| `htest run --all [--json]` | Run every pipeline that has a `test.toml`. |
| `htest list [--json]` | List the runnable pipelines and their skip reasons. |
| `htest check <id>... [--json]` | Check the prerequisites of one or more pipelines. Nothing else starts. |
| `htest check --all [--json]` | Check the prerequisites of every pipeline. |
| `htest lint` | Check `pipelines.json` and every `test.toml` for host port conflicts. |

A pipeline ID is its folder name under `pipelines/`.

## Prerequisites: `[[requires]]`

A `test.toml` can declare any number of commands that must succeed before the pipeline can run:

```toml
[[requires]]
command = ["python3", "-c", "import pydicom"]
message = "pydicom is not installed. Run: pip install pydicom"
```

- `command` is required and must not be empty. It runs without a shell, from the pipeline folder, with stdin closed.
- `message` is optional. It is shown when the command fails, so say how to fix the problem.
- A requirement passes when its command exits 0 within 10 seconds. A non-zero exit, a timeout, or a program that cannot be started is a failure.

`htest run` checks the prerequisites first, after the `[skip]` check. If any fail, it prints them and does not start the pipeline's hooks, services or Harmony. The pipeline counts as failed.

Use `[[requires]]` for tools that hooks need but cannot install, such as Python modules. Hooks can still check for programs on `PATH` with `require_tools` from `hooks/lib.sh`.

## `htest check` output

Exit codes:

- `0`: every prerequisite is met.
- `1`: at least one prerequisite is missing. The report is still printed.
- `2`: usage error. Examples: no pipeline selected, an ID with no `test.toml`, or a `test.toml` that does not parse.

With `--json`, stdout holds one array with one object per pipeline. Harmony Runner parses this shape, so treat it as a contract:

```json
[
  {
    "id": "dicomweb",
    "ok": false,
    "failures": [
      {
        "command": ["python3", "-c", "import pydicom"],
        "message": "pydicom is not installed. Run: pip install pydicom",
        "detail": "ModuleNotFoundError: No module named 'pydicom'"
      }
    ]
  },
  { "id": "basic-echo", "ok": true, "failures": [] }
]
```

- `command` is the declared argv array.
- `message` is an empty string when the `test.toml` gives none.
- `detail` holds the last 20 lines of stderr, or of stdout when stderr is empty. When the command could not run, it holds the spawn error or `timed out after 10s`.
