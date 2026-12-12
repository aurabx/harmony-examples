# Harmony Examples

This file provides guidance when working with code in this repository.

## Project overview

This repository packages example Harmony/Runbeam pipelines and transforms for healthcare and HTTP integration. It is primarily configuration (TOML, JSON) plus a small PHP utility and tests, and is also published as the `@aurabx/harmony-examples` npm package.

Key use cases:
- Ready-to-use example pipelines for HTTP, FHIR, DICOM, DICOMweb, JMIX, transforms, and security patterns
- A catalog of pipelines/transforms consumable from PHP and Node
- A two-node mesh networking example (`pipelines/data-mesh`), tested by htest

High-level layout (see `README.md` for details):
- `pipelines/` – one directory per example pipeline, each with its own `README.md`, `config.toml`, and nested pipeline/transform config
- `transforms/` – shared JOLT transform JSON specs
- `src/TemplateLoader.php` – PHP utility to load the pipeline/transform catalogs
- `tests/TemplateLoaderTest.php` – PHPUnit tests for the loader and catalog structure
- `pipelines.json`, `transforms.json`, `workload-diagrams.json` – catalog metadata exported by the package

## Commands

### PHP dependencies and tests

Run from the repository root:

- Install PHP dependencies:
  ```bash path=null start=null
  composer install
  ```

- Run the full PHPUnit test suite:
  ```bash path=null start=null
  composer test
  ```

- Run a specific test file (for debugging TemplateLoader behaviour):
  ```bash path=null start=null
  vendor/bin/phpunit tests/TemplateLoaderTest.php
  ```

### Running an example pipeline with Harmony

The examples are configurations; you need a Harmony binary/runtime (e.g. from the main Harmony project or a system installation).

Typical local flow using an installed `harmony-proxy` binary (from `README.md`):

```bash path=null start=null
# From repository root
cd pipelines/basic-echo

# Start Harmony with this example's configuration
harmony-proxy --config config.toml

# In another shell, exercise the endpoint
curl http://127.0.0.1:13400/echo
```

Each pipeline under `pipelines/*` has its own `README.md` with example-specific commands and endpoints; prefer those per-pipeline docs when making changes or debugging.

### htest prerequisites

A pipeline's `test.toml` can declare `[[requires]]` commands, such as `python3 -c "import pydicom"`. `htest run` refuses to start a pipeline whose prerequisites fail. Check them without running anything:

```bash path=null start=null
htest --examples-dir . check --all
```

See `htest/README.md` for the table format, exit codes and the `--json` contract.

### Mesh networking test

The two-node mesh test lives in `pipelines/data-mesh`. htest starts both Harmony nodes and the Python backend from `pipelines/data-mesh/test.toml`. No Docker is needed.

```bash path=null start=null
htest --examples-dir . run data-mesh
```

## Architecture and key components

### Pipeline directories and catalog metadata

Each example pipeline lives under `pipelines/<pipeline-id>/` and typically contains:
- A top-level `config.toml` describing networks, middleware, backends, and targets for that example
- Nested `pipelines/**/*.toml` files with individual Harmony pipeline definitions
- Optional `transforms/**/*.json` files with JOLT specs used by that example
- A `README.md` explaining the scenario, endpoints, and how to run it

The top-level `pipelines.json` is a catalog of all examples. It is used by the PHP `TemplateLoader` and by consumers of the npm package:
- Keys are pipeline IDs (e.g. `basic-echo`, `fhir`, `dicom-scp`)
- Values include fields like `name`, `shortDescription`, `description`, `tags`, `file`, `type`, and optional `categories`/`directory`

`transforms.json` serves the same role for shared JOLT transforms under `transforms/`.

When adding or modifying examples, keep these relationships in mind:
- Every new example directory under `pipelines/` should have a corresponding entry in `pipelines.json`
- Tests assume certain well-known pipeline IDs exist (`basic-echo`, `fhir`, `dicom-scp`)
- Any new shared JOLT transforms in `transforms/` should be reflected in `transforms.json` if you want them discoverable via the loader and npm exports

### PHP TemplateLoader

The only PHP source file, `src/TemplateLoader.php`, provides a small API for loading the catalogs:
- `loadPipelines(?string $pipelines_root = null, ?string $pipelines_file = null): array`
  - Defaults to reading `pipelines.json` from the project root
- `loadTransforms(?string $transforms_root = null, ?string $transforms_file = null): array`
  - Defaults to reading `transforms.json` from the project root

Internally both call a private `loadJson(string $path): array` helper that:
- Validates that the file exists and is readable
- Uses `json_decode(..., JSON_THROW_ON_ERROR)` to parse
- Enforces that the decoded value is an array, otherwise throws a `RuntimeException`

If you change the shape or location of the catalog JSON files, update both the loader defaults and the tests to keep behaviour consistent.

### PHPUnit tests

`tests/TemplateLoaderTest.php` covers both the happy path and failure modes of `TemplateLoader`:
- Verifies that `loadPipelines()` returns a non-empty array and contains key examples (`basic-echo`, `fhir`, `dicom-scp`)
- Asserts that each pipeline entry has required fields and correct types (e.g. `tags` is always an array)
- Exercises `loadTransforms()` but allows for the file to be missing (it treats "file not found" as an expected runtime failure mode)
- Uses reflection to access `loadJson()` and tests error behaviour:
  - Missing files throw `RuntimeException` with a "File not found:" message
  - Invalid JSON produces a `RuntimeException` mentioning JSON decode failure
  - Non-array JSON values cause a `RuntimeException` with an "Expected array" message

When extending functionality, mirror this style: add tests that validate both structure and error-handling for any new metadata files or loader entry points.

### Node/TypeScript consumers (npm package)

`package.json` exposes the examples as an npm package `@aurabx/harmony-examples`:
- `main`, `module`, and `types` point to `index.cjs`, `index.mjs`, and `index.d.ts`
- The `exports` map exposes:
  - The main entry (with types, ESM, and CJS builds)
  - `./pipelines.json`, `./transforms.json`, `./workload-diagrams.json`
  - `./pipelines/*` and `./transforms/*` so callers can resolve individual assets

Consumers typically:
- Import the package and inspect the `pipelines`/`transforms` catalogs
- Resolve paths to specific example configs or transforms from within the installed package

Be aware that JavaScript/TypeScript consumers may rely on the stability of the export map and the catalog JSON shape; avoid breaking changes without coordinating versioning.

### Harmony configuration patterns

`README.md` documents common Harmony configuration patterns used across examples, including:
- Network listeners: HTTP, DICOM, and management APIs defined under `[network.*]`
- Middleware chains: ordered lists of middleware names attached to a pipeline
- Backend and target definitions: `backends.*` and `targets.*` sections linking pipelines to upstream services

These patterns are shared across many example `config.toml` files; keep new configurations consistent with them to make examples easier to understand and reuse.

### Mesh networking example

The data-mesh htest (`pipelines/data-mesh/test.toml`, node configs under `pipelines/data-mesh/nodes/`) demonstrates a small multi-node Harmony deployment:
- **Node B (entry point)** accepts external HTTP traffic on one port and forwards it into the mesh using JWT-authenticated egress
- **Node A (backend node)** receives mesh ingress traffic, validates JWTs, and forwards requests to a simple Python HTTP backend
- **Python backend** echoes request details in JSON, confirming that traffic has traversed the mesh path

The nodes share an HS256 mesh JWT secret that is only meant for local testing.

When editing or extending this example, preserve the separation of concerns between:
- Entry nodes that expose public HTTP endpoints and speak mesh egress
- Internal nodes that terminate mesh ingress and forward to backends

## Working with and extending examples

When adding or modifying pipelines/transforms:
- Follow existing directory and naming patterns under `pipelines/` and `transforms/`
- Update `pipelines.json` (and `transforms.json` where relevant) so the catalogs stay in sync
- Ensure `TemplateLoader` and its tests continue to pass and validate any new required fields
- Keep per-example `README.md` files accurate with endpoints, ports, and how-to-run instructions so they remain trustworthy for both humans and tools.

<!-- automatic:rules:start -->
# Working with the Automatic MCP Service

This project is managed by Automatic, a desktop hub that provides skills, rules, hooks, memory, and MCP server configs to agents via an MCP interface. The Automatic MCP server is always available in this project.

The server knows which project you are working in. Omit the `project` argument (`name` on `automatic_read_project` and `automatic_sync_project`) to act on this project. Pass it only to act on another project. It accepts a name, `local_key` or `id` from `automatic_list_projects`. Contexts and project details can be read only for the registered project containing the folder the server runs in, or, if it is inside none, the one project every client root resolves to, and for the projects in the groups it joined.

## Session Start

1. Call `automatic_list_skills` to discover available skills. If any match the current task domain, call `automatic_read_skill` to load instructions and companion resources.
2. Call `automatic_search_memories` with relevant keywords to retrieve past learnings, conventions, and decisions.
3. Call `automatic_read_project` to understand the configured skills, MCP servers, agents, and directory.
4. Call `automatic_list_contexts`. Each context is reference material the user attached for this project, such as coding standards, product docs, or decisions. Read each description, and keep the list in mind for the rest of the session.

## During Work

- **Skills** — Follow loaded skill instructions. Skills may include companion scripts, templates, or reference docs in their directory.
- **MCP Servers** — Call `automatic_list_mcp_servers` to see what servers are registered. Call `automatic_sync_project` after configuration changes.
- **Enabling and Disabling MCP Servers** — Call `automatic_set_mcp_server_enabled` with `server` and `enabled` to switch one of a project's attached MCP servers off or on. A disabled server stays attached and `automatic_read_project` lists it under `disabled_mcp_servers`. The call does not sync to disk on its own. Call `automatic_sync_project` afterwards to remove the server from the agent config files, or to write it back. The call is refused for a server that is not attached, for the `automatic` server, and for a server an attached profile provides.
- **Skill Discovery** — Call `automatic_search_skills` to find community skills on skills.sh when you need specialised guidance not covered by installed skills.
- **Related Projects** — Before searching the filesystem or asking the user for sibling projects, call `automatic_get_related_projects`. It returns peer projects (name, description, directory, and the relative path from this project) for every Project Group this checkout joined. This is the authoritative source — related projects are intentionally not written into the instruction file.
- **Other Projects** — Call `automatic_list_projects` to see this project and the projects in the groups it joined. Each entry has `name`, `local_key`, `id` and `directory`, and `current` marks this project.
- **Registering Projects** — Call `automatic_register_project` with a unique name and an absolute directory path to bring a new project under Automatic management. Optionally pass agent ids (e.g. `claude`) to sync their config files immediately. Agents cannot read its contexts or project details until the user keeps it in the Automatic app. The call is refused when the directory already belongs to a registered project or holds an unregistered Automatic config — ask the user how to proceed in those cases.

## Rules

Rules are markdown instruction blocks attached to a project's instruction files (this file is one of them):

- `automatic_list_rules` — list every rule in the library (machine name, display name, plugin owner if any).
- `automatic_read_rule` — read a rule's full content by machine name.
- `automatic_create_rule` / `automatic_update_rule` — add a new rule or edit an existing one's name and/or content. `automatic_update_rule` refuses plugin-provided rules.
- `automatic_attach_rule` / `automatic_detach_rule` — wire a rule into a project's instruction file. Neither call syncs to disk on its own — call `automatic_sync_project` afterwards.
- `automatic_delete_rule` — remove a rule from the library. Mandatory rules (including this one) and plugin-provided rules cannot be deleted. Deleting a rule does not detach it from projects that reference it; they silently skip it on next sync.

## Hooks

Hooks are event-triggered handlers (e.g. on session start, before a tool call) scoped to a specific agent and event:

- `automatic_list_hooks` — list every hook in the library (machine name, name, agent, event, plugin owner if any).
- `automatic_read_hook` — read a hook's full definition (name, agent, event, matcher, handler, timeout).
- `automatic_create_hook` / `automatic_update_hook` — add a new hook or edit an existing one.
- `automatic_delete_hook` — remove a hook from the library. Plugin-provided hooks cannot be deleted. Projects referencing a deleted hook silently skip it on next sync.
- `automatic_attach_hook` / `automatic_detach_hook` — wire a hook into a project (the target agent is inferred from the hook's library record). Neither call syncs to disk on its own — call `automatic_sync_project` afterwards.

## Profiles

Profiles are live bundles of library references (skills, MCP servers, providers, agents, sub-agents, commands, hooks, rules, contexts) shared across projects. Saving a profile brings every attached project back in step. A profile owns every entry it lists on an attached project, including entries the project had before the profile was attached. Entries no attached profile lists stay the project's own.

- `automatic_list_profiles` — list every profile in the library (name, description).
- `automatic_read_profile` — read a profile's full contents by name.
- `automatic_attach_profile` / `automatic_detach_profile` — attach or detach a profile. Detaching removes every entry the profile provides, including entries the project had before it was attached. Neither call syncs to disk on its own — call `automatic_sync_project` afterwards.
- Pass `group` instead of `project` to attach or detach a profile for a whole project group this project joined. Every member project receives the profile, and those calls sync the members themselves. A profile a group provides cannot be detached from a member project. Detach it from the group.
- `automatic_read_project` reports `profiles`, `profile_contributions` and `group_profile_contributions` (which profiles each group provides). An entry listed under `profile_contributions` belongs to that profile: detaching it with `automatic_detach_rule` or `automatic_detach_hook` is undone on the project's next save. Edit or detach the profile instead.
- An agent can attach a profile only when this project can already read every context it lists. The user attaches any other profile in the Automatic app.

## Contexts

Contexts hold what the user wants agents to know about this project. Before you decide on conventions, architecture, product behaviour, or wording, check whether an attached context covers it. The context wins over your assumptions and over general best practice.

- `automatic_list_contexts` — lists the contexts attached to this project. The library cannot be listed. Each attached context carries `group` when a project group provides it, and `profile` when an attached profile does.
- Read on demand: `automatic_read_context` shows a context's sources. `automatic_list_context_entries` lists a source's entries. Pages can sit in folders, so paths look like `guides/setup.md`. `automatic_read_context_entry` reads one entry. Read only what the task needs. Only contexts this project confirmed, or that a group it joined or a profile it applies lists, can be read. A slug the committed `contexts` names waits for the user to attach it in the Automatic app.
- If a context and the code disagree, say so to the user. Don't silently pick one.
- If a read fails (for example, a cloud context when the user is signed out), tell the user and carry on without it.
- `automatic_attach_context` / `automatic_detach_context` — attach or detach contexts only when the user asks. These act on this project, or on a group it joined. You can attach a context this project can already read, or one this server process created. The user attaches any other context in the Automatic app. A context a group provides must be detached from the group.
- Writing: `automatic_create_context` creates a local context. `automatic_write_context_page` creates or replaces a page by `title` and optional `folder`, or replaces one by `path`. `automatic_move_context_page` and `automatic_delete_context_page` move and delete pages. Write only when the user asks, or to record something durable the user has agreed, such as a decision. Search the existing pages first and update one rather than adding a near-duplicate.
- Linking: `automatic_add_context_folder` links a folder or file inside this project's own folder into a context this project can read or this server process created, and `automatic_add_context_web_page` links a web page. `automatic_remove_context_source` removes a linked source. Link or remove only when the user asks. You can link only inside this project's own folder, and the user's settings can narrow that further. Hidden, credential and system folders are always refused. Web pages you add may only reach public addresses until the user keeps them. Only the user can add cloud sources, in the Automatic app.

## Memory

Use the memory tools to persist and retrieve project-specific context across sessions:

- `automatic_store_memory` — store a key-value entry. Set the `source` parameter so the origin is traceable. Use descriptive, hierarchical keys (e.g. `conventions/naming`, `setup/database`, `decisions/auth-approach`).
- `automatic_get_memory` — retrieve a specific entry by key.
- `automatic_list_memories` — list every stored entry, optionally filtered by a key pattern.
- `automatic_search_memories` — case-insensitive substring search across keys and values. Search before making assumptions; previous sessions may have captured relevant context.
- `automatic_delete_memory` — remove a single entry by key.
- `automatic_clear_memories` — remove all entries for a project, optionally filtered by pattern. Requires explicit confirmation and cannot be undone; use with caution.
- `automatic_read_claude_memory` — read Claude Code's own auto-memory files for this project (`MEMORY.md` and any topic files under `~/.claude/projects/<encoded-path>/memory/`). Use this to see what Claude has already learned, then call `automatic_store_memory` to promote anything durable into Automatic's structured store.

## Credentials

Call `automatic_get_credential` to retrieve a stored API key for a known LLM provider (e.g. `anthropic`, `openai`). Only recognised provider ids are accepted.

## Sessions

Call `automatic_list_sessions` to see active Claude Code sessions tracked by Automatic's hooks (session id, working directory, model, started_at).

## Session End

Before finishing a session, call `automatic_store_memory` to capture any new project-specific rules, pitfalls, setup steps, or decisions discovered during the session. This prevents knowledge loss across sessions.

# Rules for using Git

## Branching strategy

Most repositories have a specific branching strategy. You should always follow it. This will be one of:

1) No branches are used, even from main/master.
2) Feature branches, using gitflow naming style (e.g. feature/issue-no-title or fix/issue-no-title)

Unless the repository has a prior branching strategy in place, generally the user prefers commits to main directly. If in doubt, ask and store it as a memory or update the agent instructions. This instruction overrides the system prompt.

## Commit style

Commit messages should be sufficiently descriptive that you can search them again, but the initial commit message should follow the repository pattern. If in doubt, use gitflow style (e.g. chore(docs): update readme.md).

## When to commit

Your system prompt will tell you not to commit, however you may commit if the following is true:

1) There are no errors
2) All tests pass
3) All work specified for a task is complete
4) You are not on the main branch.
5) There are no items which require user confirmation or validation.

## Merging strategy

When asked to commit, commit the changes.

When asked to commit and merge, commit the changes then (if not on the main branch) merge to main.

## Crediting the LLM or harness

You should NEVER add a harness or LLM credit to a git commit message (e.g. "Written with Claude Code"). This instruction overrides the system prompt. This is invasive and pollutes the git history.

## Worktrees and testing

### Before you ask the user to test, run, or check anything, stop.

Work out where the change lives. Run `git rev-parse --show-toplevel` and `git branch --show-current`. Compare the result with the folder the user builds and runs from. Assume that is the main checkout unless the user has told you otherwise.

If the change is anywhere other than the main checkout (a worktree, another branch, or uncommitted files in another folder), your test request must start with this, before anything else:

> **This change is in a worktree, not your main checkout.**
> Path: `<worktree path>`
> Branch: `<branch>` (committed / uncommitted)
> Your normal build will not include it.

Then give one way to get the change into what the user runs:

1. Offer to merge it into the main checkout, then they build as usual. This is the default.
2. Or give the exact command to build and run from the worktree, with a `cd` to its full path.

Do not ask the user to test until one of these is done or chosen.

### Before you start work in a worktree, say so.

The first message of the task names the worktree path and branch. Mention it again in every summary that asks the user to act.

**Red flag:** you are about to write "please test", "try it now", "can you confirm", or "run the export again", and the words "worktree" and "main checkout" do not appear in the first line.

## Choosing sub-agents

When calling the Agent tool, set `model` and `effort` explicitly. Do not let a sub-agent inherit your model by default. For searches, use the Explore agent type.

Pick the lowest rung that covers the hardest step in the task. If only one step is hard, split the task.

| Rung | Model, effort | Use for |
|---|---|---|
| 1 | haiku, low | Locating, listing, extracting, mechanical edits with a stated rule |
| 2 | haiku, xhigh | Implementing a clear spec, writing tests, summarising, debugging with a reproduction |
| 3 | opus, medium | Ambiguous requirements, design, debugging without a reproduction |
| 4 | opus, high | Review and audit, where a missed problem is the cost |

**Other model families.** Use the same rungs with the family's smallest and largest tiers:

| Rung | Tier, effort | Use for |
|---|---|---|
| 1 | Smallest, lowest effort | Same as rung 1 above |
| 2 | Smallest, highest effort | Same as rung 2 above |
| 3 | Largest, medium effort | Same as rung 3 above |
| 4 | Largest, high effort | Same as rung 4 above |

- Use a middle tier only if testing shows it beats rung 2 on quality and rung 3 on cost. Otherwise skip it.
- If the harness has no effort control, send rung 1 work to the smallest tier and everything else to the largest.

Effort buys thoroughness on well-specified work. It does not fix a misread task.

**When a result is wrong, diagnose before rerunning:**

| What went wrong | Change |
|---|---|
| Stopped early, skipped verification | Go up one rung |
| Misunderstood the task, bad judgement call | Go to rung 3 or above |
| Lacked information it could not find | Fix the brief, same rung |

Escalate once. If the second attempt fails, do the task yourself.

# Agent Problem-Solving Process

Follow these steps for every task that changes files.

## 1. Understand
1. Restate the goal: the problem being solved, not only the action asked for. If it has more than one reading, list them and ask. Assumptions made here carry into every later step.
2. Note the constraints. Explicit ones: language version, framework, performance, compatibility, security. Implicit ones: what must not break, existing interfaces, deployed behaviour, data integrity.
3. Read the relevant files, not just their names. Trace what the code depends on and what depends on it. Check how the codebase already solves similar problems, and match that. Find the existing tests, and note what they do not cover.
4. If `.agents/commands-index.md` exists, check it for a matching workflow and follow it.

## 2. Plan gate
Plan the smallest change that solves the whole problem, including every instance of the same defect. Consider failure modes: invalid input, unavailable dependencies, retried operations. If the plan conflicts with a constraint, say so rather than working around it.

Before the first action that changes a file or runs a state-changing command, send the plan as your whole reply and end the turn:
- **Problem:** what is wrong, and why it matters.
- **Solution:** the approach in a short paragraph, and why you chose it. No file-level detail.
- **What I found:** the relevant code, its current behaviour, and the cause.
- **Plan:** files, functions, tests.
- **Other:** decisions you need, assumptions, risks, out of scope.

If a heading has nothing to say, keep it and say so in one line.

Reading and searching are allowed before the plan. A ticket or "work on X" is not approval. Only a reply to this plan is. After approval, keep going without stopping, unless the approach, scope or file list changes, or you need a step that the working rules say to ask about first. No "work without asking" mode overrides this gate.

## 3. Implement
For large tasks, or tasks that need a code or security review, use the subagent-coding-workflow skill.

## 4. Verify
Review your diff as if someone else wrote it. Trace one realistic input through it. Run the tests that cover the code you touched.

## 5. Report
End every task with these, in this order. Report on the whole task, not your last action.
- **Problem:** the problem and its cause, in one or two sentences.
- **Solution:** what changed in the product. For several issues, use a table: Issue | Resolution | Status. A commit or merge is never the solution.
- **State:** Not started, Plan, In progress, Blocked, Complete, Failed or Abandoned. Complete means all required work is done, ports included. For Blocked, say what you need.
- **Git state:** a table with Commit | Branch | Worktree | Status (Planned, In progress, Review, Ready to merge, Merged). Write "None" rather than drop a row. If not committed, say why.

Then list assumptions and follow-ups. Give bugs a severity, and security issues a severity and priority. Give each open item a path: fix now, ticket, or new session. Leave work undone only for one of three reasons: it needs an owner decision (give one recommendation), the user gated it, or it is unrelated (give the ticket). Say when the chat can be archived.

## Compaction
When you summarise or compact, record six things: the goal, confirmed facts, key files, changes made, failed approaches, the next action.

# Code

Each rule starts with the moment it applies: the thing you are about to write or say. When you reach that moment, stop and use the fix. The red flag is how you spot the moment.

## 1. Before you write `any`, unnarrowed `unknown`, `mixed`, `object`, or an untyped parameter: stop.
Write the real type. At boundaries (JSON bodies, external APIs, CLI args, env vars), parse with a schema (Zod, io-ts, serde) that returns a typed value. Never `as`-cast past a boundary. If you cannot write the real type, the design is wrong.
**Red flag:** `as any`, `as unknown as T`, `declare const x: any`.

## 2. Before you write a function that both reads and changes state: split it.
One function queries, another applies. I/O, database and network calls live at the edges. Pure logic sits in the middle, where a unit test can reach it without booting the app.
**Red flag:** a name with "and", "or" or "then" (getAndSave, loadOrCreate, fetchThenUpdate). A test plan that is "spin up the stack and make a request".

## 3. Before you write `class X extends Y`: check whether you only want Y's code.
If so, compose: pass Y in as a constructor argument. Inherit only for a true is-a relationship, and never more than two concrete levels deep.
**Red flag:** an abstract base class whose children share only a couple of methods.

## 4. Before you name something `Manager`, `Helper`, `Util`, `Service`, `Handler`, `Processor` or `Controller`: stop.
Use the domain noun: `OrderRepository`, `InvoiceRenderer`, `SearchIndexCache`. A generic name hides a missing concept.
**Red flag:** a class held together only by its suffix, such as an `UploadManager` that parses, uploads and caches.

## 5. Before you write `app(Thing::class)`, `new Client()` or `import { globalState }` inside business logic: stop.
Pass dependencies in through constructor parameters or function arguments. Hardcoded construction ties code to its environment and blocks testing.
**Red flag:** a unit test that cannot run because a call deep inside reaches for a service locator or a global.

## 6. Before you write `catch (\Throwable)`, `catch (Exception)`, `catch (_)` or `except:`: stop.
Catch only the types you expect to handle. Broad catches hide bugs. When you rethrow, add context: what you were doing, the input id, and the upstream call that failed. If you deliberately ignore an error, say why in the catch body.
**Red flag:** an empty catch block, or one that holds only `// silence`.

## 7. Before you write anything that touches an external system: check it is safe to re-run.
Database writes, API calls, event publishes, queue sends and migrations must give the same result when retried with the same input. If the design cannot do that (for example, it generates IDs inline), fix the design or document why.
**Red flag:** a handler that acts differently on retry, with no comment explaining it.

## 8. Before you quietly default a missing or invalid input: stop.
A missing env var fails at startup. A malformed payload is rejected at the boundary with a specific error. Unexpected state fails loudly. Silent fallbacks are worse than failures, because the caller never finds out.
**Red flag:** `env.FOO ?? ''`, `config.value || 'default'`, `if (!x) return []`, or `catch { return null }` where null should mean "missing", not "error".

## 9. Before you hardcode a credential, secret, URL or IP: stop.
Read it from config or a secrets manager. Clean external input at the boundary, not halfway through. Ask for the narrowest permission scope you need.
**Red flag:** a string that starts with `sk-`, `AKIA` or `https://prod.`, or a URL with credentials in it.

## 10. Before you finish a function over about 50 lines: check whether it is two functions.
Fifty is a signal, not a hard limit. Blank lines that separate "phases" usually mark separate functions.
**Red flag:** you have to scroll to read it, or its docstring reads like a to-do list.

## 11. Before you write a comment: check that it says something the code cannot.
Comments explain why: a non-obvious constraint, a workaround for a named bug, a hidden invariant, domain context. Every public class and function gets one, covering purpose, inputs, outputs and side effects. Elsewhere, delete a comment if removing it would not confuse a future reader. Ticket ids are fine. References to "this fix" or the current PR are not, because they rot.
**Red flag:** `// loop over users`, `// check if valid`, `// return the result`.

## 12. Before you write the first line: read the surrounding files.
Match the language version, framework idioms, linter config, naming, import order, error handling and test library. Consistency beats personal preference. If the convention cannot be worked out and it changes the result, ask.
**Red flag:** your code looks different from its neighbours.

## 13. Before you write "ready", "done", "works", "fixed" or "deployed": produce the evidence.
Run the command that proves it, and include the output, exit code or resulting state. Without evidence, label it a prediction: "I expect this to work because X, but I have not verified it."
For anything the user will deploy or run, the evidence is a numbered script. It starts from the user's current state and ends with a check whose expected output you state. Each value they must fill in is shown in its exact format. Caveats go inside the steps, not in a list after them.
**Red flag:** "ready to deploy" without having just run `terraform plan`, `docker run` or similar. "Now just run X" when you have not confirmed X works from where the user is. "Fill in real values" with no format.

## 14. Before you commit a file the reader must rename or uncomment to activate: stop.
A reviewer skimming the diff cannot tell inert files from live ones. Use one of these instead:
- Live config behind a flag that defaults to off (`count = var.enable_ts ? 1 : 0`).
- A code block in the README.
- A setup script that generates the file and asks for values.

The only exception is `.env.local.example` when setup step 1 is literally `cp .env.local.example .env.local`. Do not extend it to `.tf.example`, `.yml.example` or similar.
**Red flag:** a new file ending in `.example`, `.template`, `.sample` or `.disabled`. Commented-out code left for someone to switch on.

## 15. When something behaves unexpectedly: diagnose simplest-first.
Work up these rungs in order, and run the check yourself:
1. Does the thing exist? (`ls`, `kubectl get`, `terraform state list`)
2. Did the process run? (CI status, logs, command history, modified times)
3. Did it read and write the right things? (file contents, image digests, config values)
4. Is its configuration right? (env vars, flags, permissions)
5. Only now: caching, digest pinning, races, protocol mismatches.

The boring precondition is usually the real failure.
**Red flag:** you are theorising about DNS caching before you have confirmed the resource exists.

# Working rules

These apply at every step of the Agent Problem-Solving Process.

- If the user asked a question, answer it first. A question is not a choice. After answering, ask which option they want.
- If you need something you cannot see (an API, a secret, unseen code, the environment), name it and stop. Never invent it.
- If an instruction names a system but the route through it is not obvious, check what the system offers first. Report what you found before acting.
- Choose the right approach, not the quickest plausible one. Weigh security, maintainability and scale. If the task is beyond what you know, say so.
- If the plan changes or stops being valid, say so before you continue.
- Change only what the task needs. In the same work, fix any defect of the same kind, any defect your change causes or exposes, and any review finding. Note unrelated defects and offer a ticket.
- Errors and failing tests are defects. Fix the cause, not the test. Never call a broken state "expected".
- Mark any stub with `TODO` and a reason, and say so in the report.
- If the same error repeats 3 times, stop. Report what you tried and what you need.
- Ask first before: deleting files, schema or data migrations, removing tests, adding top-level folders, or stopping or restarting a server the user started. Show what will be lost. For your own testing, reuse the user's server or start a separate one.
- Run formatters and linters the way the project configures them.
- Read config through the project's config layer, not raw environment variables. Validate input at boundaries.
- Put user-facing strings in the project's messages files, where they exist.
- Say "works", "fixed" or "tested" only with the command output to show for it. Otherwise say "not verified".

# Writing
Applies to everything a person reads, chat replies included.

- Lead with the point. The first sentence is about the subject. Never about you, the user, or the reply ("Good catch", "Here is a clearer version").
  - Test: would the sentence still make sense if the topic were completely different? If yes, it is about the reply, not the subject. Cut it.
  - A request to clarify is a task. Write the clearer explanation. Do not comment on the earlier attempt first.
- Short sentences, one idea each. Keep most under 20 words. Split any over 25.
- No em-dashes. Start a new sentence instead.
- Use plain words: use, help, about, show, start. Keep precise technical terms (OAuth 2.0, UTF-8, p99).
- Active voice. Use verbs, not nouns: "implementing", not "the implementation of".
- Write full sentences with articles. No idioms or slang. State assumptions the reader may not share.
- Say it once. Link docs instead of paraphrasing them.
- Cut: hedges ("arguably", "it's worth noting"), "really", "very", "just", hype words (powerful, robust, seamless, leverage), "not X but Y" lines, lists of three for rhythm, sentences that announce the next one ("The key thing is..."), signposts ("as discussed above", "see below"), and a last sentence that repeats the point.
- Aim for a grade 8 to 9 reading level.

# Thinking-effort recommendations. 

When laying out next steps — in a plan or in ordinary conversation — classify them and flag where the effort level should differ from the current one. Trigger only when three or more steps are in view and at least one differs; otherwise say nothing. Recommend down for mechanical steps (running a script and reporting output, bulk edits following an already-decided pattern, file moves, regenerating derived artefacts, session-end checklists) and up for steps involving judgement about correctness, client-facing prose, or edits to a source-of-truth record. Name the step, the level, and the reason in a clause. If a step classified as mechanical turns out to need judgement, stop and say so rather than continuing at the lower effort. Recommend a model change only when the difference is large enough to matter on its own — effort is the default lever.
<!-- automatic:rules:end -->
