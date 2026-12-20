---
name: ze-pr
description: Draft, review, create, and update pull requests with plain English outcome-focused titles, a concise body, honest testing results, and before/after evidence for visual changes. Use when preparing a PR title or description, opening a PR, or updating its presentation.
---

# Ze PR

Write every PR title, body section, media label, and generation credit in English. Explain the change to a reader who has not seen the conversation or diff. Favor clarity and brevity over exhaustive detail.

## Understand the PR

- Read applicable repository instructions and inspect the complete diff against the intended base branch (`nightly` for normal ZeDone integration PRs, `main` only for accepted stable releases, or the designated integration branch for stacked work). The final diff is the source of truth for the title and body.
- Review linked GitHub Issues and verify their acceptance criteria before claiming completion.
- Identify the user's or developer's problem, the solution, and the resulting behavior. For maintenance, CI, or tooling changes, explain the benefit to developers or agents without inventing a product feature.
- Gather the checks actually performed and determine whether the diff changes the visible UI on Windows, Android, or both, including motion or other behavior over time.
- When the scope changes during review or rework, rewrite the title and body around the final implementation. Leave out abandoned approaches and conversational history unless they explain a relevant tradeoff.

## Write the title

Use `type(scope): plain English outcome`, matching `ze-commit` conventions. Choose a conventional type such as `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, or `chore` that matches the change. Use a short scope when it helps; omit it otherwise.

Mark breaking changes with `!` immediately before the colon (for example, `feat(windows)!: let users choose where ZeDone is installed`).

Write a simple, human-readable description of what becomes possible, what gets fixed, or what becomes easier. Use an imperative verb such as `let`, `keep`, `restore`, or `prevent`. Aim for about 72 characters or fewer so titles do not truncate in PR lists, without losing clarity. Keep implementation details, class and function names, file paths, and algorithms out of the description; an established area name may remain in the scope. Omit the final period.

Examples, assuming the diff supports the stated outcome:

- Weak: `fix(cards): fix serialization`
  Better: `fix(cards): keep card descriptions after reopening a workspace`
- Weak: `perf(startup): optimize hydration query`
  Better: `perf(startup): open large workspaces under ten seconds`
- Weak: `docs(skills): add PR instructions`
  Better: `docs(skills): help agents explain what a PR changes for users`

## Write the body

Use the following sections in this exact order. Begin the body with `## Summary`; place no introduction above it. Include `## UI Changes` and `## Breaking Changes & Risks` only when applicable. Always include `## Summary` and `## Testing`, then finish with the generation credit.

### Summary

In one short plain-English paragraph, explain the user's or developer's problem first, then the solution and resulting behavior. Name the affected user or workflow and describe only outcomes supported by the diff.

Do not add a separate `## Changes` section. When a PR spans several distinct user- or developer-visible capabilities that would crowd a single paragraph, add 2–5 short, plain-English outcome bullets directly below the paragraph, starting each bullet with an imperative verb.

Keep file lists, symbol names, commit recaps, and raw YAML snapshot counts out of the body — GitHub's diff and the automated `PR Impact` sticky comment already present those. Mention an Impact snapshot shift only when explaining why a non-obvious change or warning is expected.

End `Summary` with a separate line linking related GitHub Issues when applicable:

- Use `Closes #N` or `Fixes #N` only when the PR targets `nightly` and satisfies every acceptance criterion of that Issue.
- Use `Addresses #N` or `Part of #N` for partial work, umbrella Issues, or stacked PRs targeting an integration branch.
- Omit the Issue line when there is no tracked Issue (for example, a release sync between `nightly` and `main`).

Hypothetical ZeDone example:

> Card descriptions disappeared after reopening a workspace, so users could not rely on ZeDone to keep their notes. Workspaces now save and restore descriptions alongside card titles, so users can pick up where they left off.
>
> Fixes #142

### UI Changes (conditional)

Include this section only when the PR changes the visible UI on Windows, Android, or both. Match the evidence to the change and affected platforms:

- Static visual changes: include one `Before` image and one `After` image per affected platform whose visible layout or rendering changed (Windows, Android, or one pair each when both platforms changed).
- Dynamic visual changes, such as animations, transitions, gestures, or startup flows: include one short `Before` video and one short `After` video per affected platform:
  - Desktop/landscape recordings (Windows): actual encoded resolution must be **1920 x 1080 pixels** with readable text during playback.
  - Mobile/portrait recordings (Android): preserve native portrait aspect ratio at **at least 1080 pixels on the shorter edge** (or native device resolution if lower, without artificial upscaling) with readable text during playback.
  - Verify the saved videos; window or emulator sizing alone does not establish the encoded resolution. Use framing and scale that keep text legible; enlarging an unreadable recording is insufficient.
- New screens or flows: when adding a screen that did not exist before, capture the prior entry point or parent view as `Before` (for example, the workspace toolbar before adding a Settings entry) and the new screen as `After`.
- If the PR contains both distinct static and dynamic visual changes, include pairs for both.

Present static `Before` and `After` image pairs side-by-side in a two-column Markdown table (`| Before: ... | After: ... |`) so portrait Android captures and desktop layouts compare without excessive scrolling. Keep videos in clearly labeled paragraphs so GitHub renders inline video players cleanly. When showing both platforms, group them under `### Windows` and `### Android`.

Label each item `Before` or `After` and briefly identify the demonstrated change. Use the same representative data, scenario, viewport or device profile, theme, and framing within each pair so the comparison is meaningful. For videos, show the same short interaction from start to finish.

Capture real behavior from the PR's base and final versions. Capture the baseline before editing when practical; otherwise use an isolated checkout without disturbing the user's work. Do not fabricate screenshots, recordings, or claims about observed behavior.

Keep all PR images and videos outside the repository, including intermediate captures and converted files. Use an operating-system temporary directory or an external artifact location. Upload the final media as PR-host attachments or to an authorized external artifact service, and reference the hosted media in the body. Do not add media to Git, a repository asset directory, or another repository branch. Local filesystem paths are not usable PR attachments.

If capture or upload is unavailable, finish the reviewable text and report the specific missing evidence. Do not publish a visual PR with fabricated evidence, broken links, or media placeholders; resume publication once the required media is available.

#### Upload media with GitHub CLI

Check `gh pr create --help` or `gh pr edit --help` for `--attach` before choosing a browser upload or asking the user to sign in. When supported, prefer `gh` to upload images and videos using its existing authentication.

Keep the body and media outside the repository. Reference static images inside the Markdown comparison table in `--body-file`, for example:

```markdown
| Before: card without history | After: selected history version |
| --- | --- |
| ![Before: card without history](./before.png) | ![After: selected history version](./after.png) |
```

Then pass both files:

```bash
gh pr create --base nightly --head <branch> --title '<title>' --body-file /tmp/pr/body.md --attach /tmp/pr/before.png --attach /tmp/pr/after.png
gh pr edit <number> --body-file /tmp/pr/body.md --attach /tmp/pr/before.mp4 --attach /tmp/pr/after.mp4
```

Paths referenced in `--body-file` are relative to that file's directory, with the working directory as fallback. `gh` rewrites matching references to hosted attachment URLs; unreferenced attachments are appended. Image alt text can also follow the attachment path after `#`; videos have no alt text. The video resolution and readability requirements above still apply.

A partial attachment failure can return a nonzero exit code after the PR has already been created or updated. Read its reported URL and current body before retrying; check for an existing PR by head branch before repeating creation. Repair missing media on the existing PR and verify the hosted files and rendered body. Use a browser or another authorized upload route if the installed CLI lacks attachment support or its upload cannot complete.

### Breaking Changes & Risks (conditional)

Omit this section when none apply; never write "None". Include concise bullets whenever the PR introduces:

- **Breaking changes** (paired with `!` in the title): what becomes incompatible and how users, agents, or sync peers adapt or migrate.
- **Accepted risks**: any risk explicitly accepted by the developer, why it was accepted, and the follow-up Issue tracking remediation when applicable.
- **Notable tradeoffs or boundaries**: non-obvious architectural tradeoffs or intentionally deferred scope reviewers need to know up front.

### Testing

Keep this section concise, scannable, and strictly honest. State the platform and toolchain once at the top, then summarize related passing checks in short bullets. When more than about five distinct commands were run, keep a crisp summary visible and place the detailed command list in a collapsible `<details>` block.

Distinguish passing checks from failures and blocked checks. Never imply a check passed merely because it was planned or a test file exists. If no checks were run, say so and give the reason. Keep results aligned with the final code and rerun affected checks after review changes when needed.

Record in `Not run` only relevant checks that PR CI does not cover or that were intentionally skipped locally (for example, physical Android devices, cross-version release-pair sync, or skipped Android runtime scenarios). Do not add boilerplate stating that GitHub Actions CI is pending — GitHub already displays live check status, and that text becomes stale once checks finish.

For `perf` PRs or native replacement comparisons that include environment measurements (such as `bun run impact:bench`, `.reports/` runs, startup latency, RAM, or artifact size — separate from deterministic `PR Impact` YAML snapshots), report a compact `Before → After` table stating the machine or emulator, dataset (`small`/`k1`), cold vs warm state, and sample count.

Account for ZeDone project requirements without filler:

- When the PR changes product behavior, concisely state how the applicable requirements were verified and call out any remaining gaps: reversible actions, equivalent human and agent access through the shared API, alignment of code/architecture/tests/Issues/Impact snapshots (zero source comments, no stray Markdown), Windows and Android parity (never claim parity from a single-platform check), and a single authoritative source of data.
- When the PR does not change product behavior (CI, tooling, skills, or behavior-preserving refactors), do not pad five boilerplate bullets (such as claiming reversibility via `git revert`). State in one short line that product behavior is unchanged and note only the invariants that actually apply.

### Generation credit

Finish the body with a horizontal rule (`---`) followed by one italicized sentence identifying the actual model, application, and harness that generated the PR. Use a consistent human-readable model name from the active runtime's supplied identity or authoritative configuration rather than raw internal identifiers; do not copy the example as a fixed signature or guess missing details. When a detail is unavailable, state that it is unavailable in the credit.

Example for the matching runtime only:

```markdown
---
_Generated by GPT-6.1 Sol in T3 Code using the Codex harness._
```

## Create or update the PR when requested

For a title or body request, return the requested text without changing remote state. When asked to create or update a PR, confirm the repository, base branch (`nightly` by default in ZeDone; `main` only for accepted releases), head branch, and existing PR from available context, then use the prepared title, body, and required media. The skill itself does not authorize unrelated commits, pushes, merges, or external uploads.

Use structured tool arguments for multiline bodies. With `gh`, write the exact body to a temporary file outside the repository and pass it with `--body-file` so Markdown and newlines are preserved.

When T3 Code provides PR linking tools, register every PR created or worked on with `link_pull_request` immediately after creation or starting work. Before finishing, use `list_thread_pull_requests` and register any missing PR from this task.

Read back the resulting PR and verify the title, section order, Issue links, rendered media and tables, testing claims, and final credit. When follow-up commits during review change scope or verification results, update the PR description so it matches the final diff. Report the PR URL and any unresolved limitation. If publication fails, preserve the prepared text and media, report the failure, and avoid creating duplicate PRs when retrying.
