# Changelog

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
