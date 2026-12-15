# AI Models for Developers section

The profile `README.md` has a section called **AI Models for Developers**. It is not written by hand. A small Rust program in `rust/` rebuilds it from OpenRouter data, and a GitHub Actions workflow runs that program once a day.

This document explains how the section is produced, what needs manual upkeep, and what to check when it stops updating.

## How it works

1. The workflow `.github/workflows/update_ai_models.yml` runs daily at 00:00 UTC. It can also be started by hand from the Actions tab ("Update AI model trending" → "Run workflow").
2. It runs `cargo run` in `rust/`.
3. The program fetches the data, builds the Markdown, and replaces everything between these two markers in `README.md`:

   ```
   <!-- AI-TRENDING:START -->
   <!-- AI-TRENDING:END -->
   ```

4. The workflow commits `README.md` and pushes it to `main`.

Anything outside the markers is never touched. Do not edit the text between the markers by hand; the next run overwrites it. Change `rust/src/main.rs` instead.

## Where the data comes from

| Source | Used for | Stability |
|---|---|---|
| `https://openrouter.ai/api/v1/models` | Model names, providers, prices, context size, capabilities, release dates, the "moderated" flag | Public API, no key needed |
| `https://openrouter.ai/rankings` | Weekly usage ranking, development-task shares, intelligence scores | Read from data embedded in the page; no public API exists |
| `POLICY_NOTES` in `rust/src/main.rs` | Known Usage Restrictions table and the ⚠️ marker | Written by hand |

The rankings page is the fragile part. The program reads the JSON that the page ships to the browser. If OpenRouter restructures the page, the tables that depend on it are left out, the other tables still update, and the workflow run shows a warning such as `Skipping the weekly usage table`.

## The tables

| Table | Ranked by | Needs the rankings page |
|---|---|---|
| Best Models for Development | Share of spend on software tasks, last 30 days | Yes |
| Top Models by Development Task | Share of spend per task, plus the model with the most tokens | Yes |
| Best Free Models for Coding | Weekly usage, then intelligence score, then release date; free models with tool calling only | Partly (still shown without it, ordered by release date) |
| Most Used Models This Week | Tokens processed over the trailing 7 days | Yes |
| Newly Released Models | Release date | No |
| Known Usage Restrictions | Fixed order in the code | No |

Notes on reading them:

- **"Best" means most paid for.** Dev Share reflects what developers spend on, which favours expensive models. It is not a quality benchmark.
- **Intelligence** is the Artificial Analysis Intelligence Index, a general score. The rankings page does not embed a coding-specific score.
- **Reverse engineering has no category** on OpenRouter. Security Assessment is the nearest one.
- **Duplicates are removed.** Variants such as `:free`, `:batch` and `:tee` are dropped when the base model is listed, and `~…-latest` aliases are ignored. That is why "Models tracked" is lower than the number of entries the API returns.

## Restrictions column

Each model table has a Restrictions column with two possible icons:

- 🚧 **Moderated**: OpenRouter's `is_moderated` flag for the model. The provider screens prompts against its usage policy. Updated automatically.
- ⚠️ **Usage limits**: the model's id starts with an `id_prefix` listed in `POLICY_NOTES`. Maintained by hand.

A `-` means no restriction is known to this page. It does not mean the model has none: every model has its own built-in refusals, and every provider has an acceptable-use policy.

## Maintaining the Known Usage Restrictions table

This is the only part that does not refresh itself. It lives in `POLICY_NOTES` near the top of `rust/src/main.rs`.

To add or change an entry:

1. Edit or add a `PolicyNote` with the provider, the model family, the restriction, a status, and at least one source URL.
2. Set `id_prefix` to the narrowest OpenRouter id prefix the restriction covers, for example `google/gemini-4` rather than `google/`.
3. Use status `Confirmed` only when the provider itself stated it, and `Reported` for press coverage.
4. Update `POLICY_REVIEWED` to the date you rechecked the list.

The table is published on a public profile, so keep every claim sourced and worded no more strongly than the source supports.

State at the last review (2026-12-15):

- Included: Anthropic and OpenAI (Confirmed); Google, Tencent and Meta (Reported).
- Left out for lack of a solid source: MiniMax, Amazon, xAI, DeepSeek.

## Running it locally

From the `rust/` directory:

```
cargo run
```

This rewrites `../README.md` in place. It needs a Rust toolchain and the OpenSSL development headers (`libssl-dev` and `pkg-config` on Ubuntu). Without them, the official Rust Docker image works:

```
docker run --rm -u $(id -u):$(id -g) \
  -e CARGO_HOME=/tmp/cargo -e CARGO_TARGET_DIR=/tmp/target \
  -v "$PWD":/repo -w /repo/rust rust:1 cargo run --locked
```

Run that from the repository root. The build output stays inside the container.

## Settings

Constants at the top of `rust/src/main.rs`:

| Constant | Value | Meaning |
|---|---|---|
| `TOP_N` | 10 | Rows per table |
| `NEW_DAYS` | 7 | How long a model keeps the 🔥 marker |
| `SUMMARY_CHARS` | 110 | Maximum length of the description line under a model name |
| `BAR_WIDTH` | 12 | Width of the bar charts |

## When it stops updating

| Symptom | Likely cause | What to do |
|---|---|---|
| A usage or development table is missing | The rankings page changed | Read the warning in the workflow run, then fix `fetch_rankings_page` or `query_data` in `rust/src/main.rs` |
| The whole section is stale and the run failed | The models API failed, or the build broke | Open the failed run in the Actions tab and read the log |
| The run succeeded but nothing was pushed | The rebase onto `main` was aborted | Re-run the workflow |
| No runs at all | GitHub pauses scheduled workflows after 60 days without repository activity | Re-enable the workflow in the Actions tab |

## Open item

As of 2026-12-15 the workflow had not yet run on GitHub with the rewritten program; it had only been run locally. The first scheduled run after that date is the first real test.
