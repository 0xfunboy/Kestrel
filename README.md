<p align="center">
  <img src="docs/assets/banner.svg" width="100%" alt="Kestrel — a voice and screen agent for Windows, built in Rust">
</p>

<p align="center">
  <a href="https://github.com/0xfunboy/Kestrel/actions/workflows/windows.yml"><img alt="Windows CI" src="https://github.com/0xfunboy/Kestrel/actions/workflows/windows.yml/badge.svg"></a>
  <img alt="Windows x64" src="https://img.shields.io/badge/Windows-x64-2373CC">
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-C96336">
  <img alt="egui and Glow" src="https://img.shields.io/badge/egui-Glow-247C91">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-22866C"></a>
</p>

<p align="center">
  <a href="https://github.com/0xfunboy/Kestrel/releases/download/v0.2.1/Kestrel-windows-x64.zip"><img src="docs/assets/download.svg" width="338" alt="Download Kestrel 0.2.1 for Windows x64 (portable ZIP)"></a>
  <br>
  <a href="https://github.com/0xfunboy/Kestrel/releases/download/v0.2.1/kestrel.exe">Standalone EXE</a> ·
  <a href="https://github.com/0xfunboy/Kestrel/releases/download/v0.2.1/SHA256SUMS.txt">SHA-256 checksums</a> ·
  <a href="https://github.com/0xfunboy/Kestrel/releases/tag/v0.2.1">Release notes</a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#choose-how-kestrel-acts">Modes</a> ·
  <a href="docs/providers.md">Providers</a> ·
  <a href="docs/guida-it.md">Guida italiana</a> ·
  <a href="SECURITY.md">Security</a>
</p>

**Kestrel** is a Windows desktop assistant that works from a screenshot and the controls an app exposes to Windows. Ask where a button is, preview a sequence of steps, or let Kestrel operate a test window. You can type, hold a key to dictate, or start a two-way Gemini Live session.

<p align="center">
  <img src="docs/assets/hud-drive.png" width="660" alt="Kestrel floating toolbar with the four modes, microphone, text field, Live and Stop controls">
</p>

> [!IMPORTANT]
> **0.2.1 is a Windows x64 preview.** Start with **Dry-Run** and a disposable window. Drive Auto can send real input without a prompt. Press **Stop** or tap **Esc twice within 900 ms** to interrupt a task. Stopping cannot reverse an action.

## Quick start

### 1. Build on Windows

If you have the portable ZIP, extract it and start `kestrel.exe` as a standard user. The toolbar and settings use egui with the Glow renderer. Windows needs a graphics driver with working OpenGL support. The overlay and tray menu use native Windows APIs. Models run separately.

To build from source, install Rust stable with the `x86_64-pc-windows-msvc` toolchain, Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK. Open PowerShell in a normal user session.

```powershell
git clone https://github.com/0xfunboy/Kestrel.git
cd Kestrel
cargo build --locked --release -p kestrel-app
.\target\release\kestrel.exe
```

Kestrel opens in English by default. To switch to Italian, open **Settings** using the gear on the toolbar, choose **Italiano** under **Interface language** and select **Save**. The toolbar, settings and tray menu update immediately. The planner and Gemini Live use the selected language for replies unless you ask for another language.

### 2. Connect a vision model

Kestrel starts with cloud access off. For a local setup, start Ollama with a vision model. The default profile expects `qwen2.5vl:7b` on port 11434. You can change the model ID to one installed on your server.

1. Open **Settings → Connection**. Choose a **Provider**, enter the **Vision model ID** and select **Save**.
2. Select **Test connection** to check the model catalog. To switch models, select one from the list, click **Use model** and save again.
3. Select **Test vision** to locate a red rectangle in a generated image. This checks the active model without sending a desktop screenshot.

See the [provider guide](docs/providers.md) for LM Studio, vLLM, OpenAI-compatible endpoints, Gemini, GemRouter and fallback behavior.

### 3. Try a reproducible task

Run the calibration target in a second terminal from the repository root.

```powershell
cargo run --locked -p kestrel-platform --example calibration
```

In **Screen and privacy → Private app**, choose **Kestrel Calibration** and select **Set app**. Use **Refresh list** if the window is missing. Check that the toolbar shows `calibration.exe`. Leave the test window visible and try the same target in three modes.

| Mode | Ask Kestrel | What to check |
| --- | --- | --- |
| **Guide** | “Point to the center of VERIFY.” | The marker lands on the button. |
| **Dry-Run** | “Preview one click on VERIFY.” | The button stays unchanged. |
| **Drive Auto** | “Click VERIFY once. Stop when you see COMPLETED.” | The button changes to COMPLETED. The window title shows the coordinates. |

The test window closes after eight minutes. It uses English labels independently of Kestrel. Append `-- --lang=it` to the command for [Italian labels and example prompts](docs/guida-it.md#calibrazione).

## Choose how Kestrel acts

| Mode | Desktop input | Approval behavior |
| --- | --- | --- |
| **Dry-Run** | None | Shows a preview on the current observation. |
| **Guide** | None | Draws visual cues and explains the next step. |
| **Background** | Windows UI Automation in the selected private app | Asks before each action. Setting a field can replace its entire value. |
| **Drive Auto** | Mouse, keyboard and supported Windows controls | Routine steps can run automatically. Sensitive actions and required assessments with missing or elevated scores prompt for approval. |

<p align="center">
  <img src="docs/assets/overlay.png" width="800" alt="Cursor, listening, target and confirmation markers on light and dark backgrounds">
</p>

### How Drive handles a request

- **Direct commands.** With the risk shortcut enabled and no private app selected, a complete request such as “Open Calculator” can launch Calculator, Notepad, Paint or File Explorer locally. “Close Edge” requests a normal close of one matching window in scope. Save prompts stay with you. Dictation still uses your transcription provider.
- **Visible targets.** The planner receives an antialiased image and up to 160 relevant controls with their centers. Outside private mode, Kestrel can look up to 512 visible desktop icons by name and check the target again before activation. Name the icon exactly and keep it unobstructed.
- **Fresh evidence.** The planner runs at most one desktop action per observation. If a Drive reply has invalid command syntax, Kestrel discards the entire reply and can request one correction on a fresh image within the step budget. A repeated action on an unchanged screen stops the task.
- **Taking over.** Click, scroll or type in another app to interrupt active Drive control. Moving the pointer alone does not stop it. Use **Stop** or double **Esc** for an explicit stop.

Local rules can block a command or require approval. The default risk threshold is 60%. Scores at or above 75% always require confirmation. The local estimator uses keywords and can miss risks. A confirmation expires after 60 seconds.

<details>
<summary><strong>See a one-time approval prompt</strong></summary>

![Example confirmation with the proposed command, risk estimate and one-time approval](docs/assets/short-confirm.png)

Check the app, target, text and effect. Scroll to the end of long commands to enable **Approve once**. Select **Deny** or press **Esc** in the prompt to reject the action. Changing the private app or saving settings resets the mode to Dry-Run.
</details>

## Voice and controls

<table>
  <tr>
    <td width="55%"><img src="docs/assets/settings.png" alt="Connection panel with a local Ollama model and cloud access off"></td>
    <td width="45%"><img src="docs/assets/settings-microphone.png" alt="Microphone picker, audio tests and model settings"></td>
  </tr>
</table>

For dictation, open **Models and voice → Transcription and Gemini Live**. Enter a supported Gemini model in **Transcription model** and set **Spoken language** to the language you speak, such as `en` or `it`. This is a separate hint for push-to-talk transcription. New profiles use `en`. Upgrades and interface language changes preserve your saved hint. Select **Save** to apply changes.

If your GemRouter gateway offers it, set **Live model** to `gemini-live:gpt-realtime-2.1` and save. This option uses the existing Gemini Live bridge and Gemini credentials. See [Live through GemRouter](docs/providers.md#live-through-gemrouter) for setup and verification.

| Control | Behavior |
| --- | --- |
| **Ctrl + Space** or hold the microphone | Records up to 60 seconds. Release to transcribe. Configure a transcription provider first. |
| **Models and voice → Test microphone** | Measures the chosen device locally for three seconds. The device test does not send audio to a provider. |
| **Live** | Shares microphone audio and updated images with Gemini Live. Select Live again or Stop to end the session. |
| **Stop** or **Esc × 2** | Cancels the active task. Drive and Background require the global emergency shortcut monitor. |
| **Tray → Quit Kestrel** | Exits the process. Use **Show or hide bar** to toggle the toolbar. |

All screenshots above use synthetic test data.

## Data flow and limits

```mermaid
flowchart LR
    A[Text or voice] --> B[Session]
    B --> C[Selected display or private app]
    C --> D[Vision planner or Live]
    D --> E{Proposed action}
    E -->|Guide| F[Overlay]
    E -->|Dry-Run| G[Preview]
    E -->|Drive or Background| H[Local rules and risk check]
    H -->|Blocked| I[Stop]
    H -->|Allowed or approved| J[Windows target check]
    J --> K[Input or UI Automation]
    K --> C
```

- **Capture scope.** Private mode follows a process and its start time. If that process owns several windows, the captured window can change. Keep sensitive content closed.
- **Network.** Dry-Run and Guide can still send images, labels and task text to a remote provider. Check every model role and fallback. An empty host list permits all otherwise eligible hosts when cloud access is on.
- **Credentials.** Windows DPAPI protects saved keys for the current Windows user. App notes and preferences remain readable. The activity panel retains up to 200 events in process memory.
- **Visual accuracy.** Dense desktops, small icons, overlapping windows and wide displays can produce incorrect targets. Prefer a single app and verify with Guide. New profiles use a 1920-pixel long edge for planning. Existing profiles keep the saved resolution. For a wide display, try 1920 or 2048 under **Screen and privacy**. Higher resolutions send more detail to your chosen model. Live video is capped at 1024.
- **Platform.** Windows x64 is the supported development target. The Linux and macOS backends are incomplete. Local builds are unsigned.

Read the [security policy](SECURITY.md) before enabling real actions or reporting a security issue.

## Project map

| Path | Responsibility |
| --- | --- |
| `crates/kestrel-app` | Native egui toolbar, settings, approval prompts and session lifecycle |
| `crates/kestrel-app/src/native` | Win32 tray menu and click-through overlay |
| `crates/kestrel-brain` | Planning, provider adapters, transcription, Live tools and risk assessment |
| `crates/kestrel-platform` | Screen capture, UI Automation, input, audio and global shortcuts |
| `crates/kestrel-protocol` | Commands, coordinates and shared types |
| `crates/kestrel-safety` | Action rules, network checks, redaction and local file protection |

## Build and verification

Run these checks from the repository root. The default test suite skips tests requiring real input, hardware or remote providers.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo build --locked --release -p kestrel-app
$test = Start-Process -FilePath .\target\release\kestrel.exe -ArgumentList --self-test -WindowStyle Hidden -Wait -PassThru
$test.ExitCode
```

Run `--self-test` in an interactive Windows session with OpenGL available. It renders synthetic toolbar, confirmation and settings views, including the Italian interface, and exercises native window protection. It skips your saved profile, providers, desktop capture and microphone. Exit code `0` means the check passed. A nonzero exit warrants checking the graphics driver and Windows session before testing real actions.

**Packaging** requires PowerShell 7 and an interactive Windows session. Run `.\scripts\Release-Windows.ps1` to build the portable ZIP, verify its contents and write SHA-256 checksums in `dist`. Use `-Stage` for a separate staging directory while a portable copy is running.

**Optional remote checks** use `.\scripts\Test-GemRouter.ps1`. The script requires a configured Freefall GemRouter profile and an Italian Windows voice. It uses synthetic images, simulated actions and synthesized audio. Running it consumes provider quota.

## License and origin

Kestrel is a Windows-focused Rust port of [Freefall](https://github.com/walidboulanouar/freefall). It retains the upstream copyright notice and is distributed under the [MIT license](LICENSE). The release script includes dependency notices in the portable package.
