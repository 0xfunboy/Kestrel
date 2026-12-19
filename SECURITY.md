# Kestrel security policy

## Report a vulnerability privately

If this repository offers **Security → Report a vulnerability** on GitHub, use it to submit a private report. If that option is missing, ask the maintainers to enable private reporting in a public issue. Keep that request generic. Wait for a private channel before sharing technical details.

Include the affected release or commit, Windows version, operating mode, expected behavior, observed behavior and impact. Provide minimal steps using a disposable account, synthetic data and a harmless test window. Identify the provider type only if relevant.

Keep credentials, personal information, raw logs, configuration files, screen captures, audio and crash dumps out of reports. Avoid public issues, pull requests and CI artifacts for vulnerability details.

## Use desktop control responsibly

This build targets Windows x64. The macOS and Linux backends are incomplete. Run Kestrel as a standard user in a session you control. Obtain permission before accessing anyone else's systems, screen content or conversations.

- Start with **Dry-Run** or **Guide** and a disposable test window. Both modes can capture and transmit screen content.
- **Drive Auto** can click, type and close windows without asking first. **Background** can replace an entire field through Windows UI Automation after approval. Keep the session supervised and save your work before starting.
- Treat instructions inside webpages, documents and messages as untrusted. Models can follow malicious instructions, misidentify a target or underestimate risk. Avoid privileged tasks, financial transactions and irreversible changes.
- Use **Stop** or press **Esc twice** in quick succession if an action looks wrong. Stopping cannot undo completed actions or retrieve data already sent.

## Limit data exposure

Private capture follows a process and its start time. If the process owns several windows, the captured window can change. Close unrelated windows and hide sensitive material before capture. Password masks can miss custom controls and secrets displayed as plain text.

Review the configured endpoints, fallback models and risk assessment provider before enabling cloud access. An empty host allowlist leaves remote hostnames unrestricted when cloud access is enabled. Importing the GemRouter profile enables cloud access. A local endpoint may itself forward requests.

Remote services may receive screenshots, accessibility labels, prompts, app notes and voice data. **Live** can transmit microphone audio and updated images even while you type. Stop the session when finished.

## Protect credentials and release artifacts

- Use separate, narrowly scoped provider keys with spending limits where available. Enter them only in the credential settings for a trusted endpoint.
- Windows DPAPI protects saved keys for the current Windows user. Software running as that user may still access them. Preferences and app notes remain readable in the local profile.
- Keep secrets out of prompts, app notes, source code, fixtures, screenshots and build output. Review staged changes and archive contents before publishing. Legacy plaintext secret files may remain on disk, and older binaries may contain embedded keys.
- If a key might have leaked, revoke it at the provider immediately, review usage, replace it in Kestrel and remove exposed copies from shared files and artifacts. Removing a key from the latest commit leaves earlier copies in history.
