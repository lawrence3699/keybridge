# KeyBridge Privacy Notice

KeyBridge is designed to work without a KeyBridge cloud service.

## Data KeyBridge stores

- provider display name;
- provider type and API base URL;
- selected model ID;
- integration routing choices;
- a masked Key hint;
- connection validation result and timestamp;
- a random token used only by the loopback gateway.

Provider API Keys are stored in macOS Keychain or Windows Credential Manager, not in the KeyBridge JSON configuration.

## Data KeyBridge sends

KeyBridge sends requests only to the provider endpoint selected by the user. It does not send analytics, advertising identifiers, crash reports, or configuration data to a KeyBridge-operated server.

When Cursor BYOK is used, Cursor states that the Key is sent over TLS to Cursor's backend for final prompt construction and is not retained after the request. This behavior belongs to Cursor, not KeyBridge.

## Clipboard

KeyBridge copies a provider Key only after the user explicitly presses “复制 Key”. Other local applications may be able to read the system clipboard. Clear it after completing Cursor setup.

## Deletion

Deleting a provider profile removes its KeyBridge metadata and requests deletion of the corresponding operating-system credential entry. Backups made before changing Codex or Claude Code settings do not contain provider Keys written by KeyBridge.
