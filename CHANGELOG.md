# Changelog

## 0.4.0 - 2026-07-17

- Third-party provider mode: paste any provider hand-out (README, config.toml, or key + base URL) and KeyBridge detects the API base, default model, and provider name, then configures Codex against that provider — key inlined via `experimental_bearer_token`, no environment variables, no terminal restart.
- Automatic routing: a pasted base URL that isn't the relay switches to third-party mode (Codex only — OpenAI-Responses providers can't serve Claude Code's Anthropic API); a bare relay key keeps the existing both-tools flow unchanged.
- Paste screen shows a "third-party detected" hint with the provider name and host; the done screen labels the Codex row with the provider and explains why Claude Code was skipped.
- Key validation now targets whichever endpoint Codex is actually configured against.
- Parser hardening: prefers labelled base URLs, strips endpoint suffixes (`/v1/models` etc.), rejects console/dashboard/installer URLs, https only; short console passwords are never mistaken for keys.

## 0.3.0 - 2026-07-16

- Added an "Advanced" section in Settings with five power-user toggles that write Claude Code / Codex config directly: hide AI attribution, Teammates mode, enable Tool Search, max thinking effort, disable auto-update.
- Max effort and disable-auto-update also apply to Codex (`model_reasoning_effort`, `check_for_update_on_startup`).
- Toggles are independent of the API key, merge-not-clobber, back up once, and turning a toggle off removes the key (reverts to the tool's default).

## 0.2.0 - 2026-07-15

- Complete redesign: paste-first single flow, Claude-style warm minimal UI, bilingual zh/en.
- Forgiving key extraction — paste anything (export lines, JSON fragments, prose, wrapped lines); KeyBridge finds the key.
- One click configures Claude Code (`~/.claude/settings.json`) and Codex (`~/.codex/config.toml`) against the relay.
- Merge-not-clobber config writers with timestamped backups, atomic writes, and one-click revert.
- Corrupt config files are backed up and rebuilt instead of failing.
- Remote-updatable relay address and model defaults with baked-in fallback; manual relay override in settings.
- Key stored only in macOS Keychain / Windows Credential Manager; remove-key strips managed entries from both tools.
- Removed the local gateway, profile manager, and Cursor assist from 0.1.0 (cross-model routing returns in a later release as a bundled local proxy).

## 0.1.0 - 2026-07-15

- Initial public preview.
- Secure provider profile storage backed by macOS Keychain and Windows Credential Manager.
- Codex API Key configuration and ChatGPT account-login switching flow.
- Claude Code local Anthropic Messages gateway with OpenAI Responses translation.
- Cursor detection and safe assisted BYOK setup.
- Automatic and manual GitHub Releases update checks.
- macOS and Windows release workflows.
