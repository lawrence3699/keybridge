# Security Policy

## Supported versions

KeyBridge is currently in early preview. Security fixes are applied to the newest release only.

## Reporting a vulnerability

Do not open a public issue containing API keys, access tokens, private logs, or exploit details.

Please use GitHub's private vulnerability reporting feature for this repository. Include:

- affected KeyBridge version and operating system;
- the smallest reproducible example;
- whether a real credential could be exposed;
- suggested mitigation, if known.

Never include a live provider API key. Revoke any credential that may already have been exposed.

## Security boundaries

- KeyBridge stores provider secrets in the operating system credential store.
- The local gateway binds only to `127.0.0.1` and requires a local client token.
- Cursor BYOK traffic is governed by Cursor's own architecture and privacy policy.
- Unsigned macOS and Windows installers will trigger operating-system warnings until project signing certificates are available.
