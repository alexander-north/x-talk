# x-talk

**Say it, then paste it.** A free, open-source dictation app for Windows and Mac.

For when the thought is there, but typing it all out... isn't happening. Press a shortcut, say what's on your mind, and press it again. Your words are on the clipboard, ready to paste.

[**Download**](https://github.com/alexander-north/x-talk/releases/latest) · [**Website**](https://alexander-north.github.io/x-talk/) · [**Guide with screenshots**](https://alexander-north.github.io/x-talk/guide/)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/images/recorder-dark.webp">
  <img src="site/images/recorder-light.webp" width="820" alt="The x-talk recorder: a glowing orange microphone button above a card with the cleaned-up text of a short dictation">
</picture>

Windows x64 · macOS 14.2+ on Apple Silicon (new) · English speech

## Why you might like it

- **It's one shortcut.** Press it from any app, talk, press it again, paste. A sound tells you when the text is ready.
- **It can tidy up after you.** Optional AI cleanup takes out the ums, repeats and changes of mind. The app keeps both versions.
- **Your history stays on your computer.** There's no x-talk account, server or analytics. Audio goes only to the transcription provider you choose.
- **There's no subscription.** Bring your own API key and pay the provider for what you use.
- **It takes meeting notes.** Record your microphone and system audio, or import a file. You get a transcript with speaker names, and a brief with decisions, action items and timestamps.
- **It stays out of the way.** The Windows installer is about 7 MB. x-talk waits in the tray or menu bar, has a compact mode, and comes in light and dark.

> **You say:** okay so um quick note for the team, the welcome guide is basically done, I just need to, no wait, I still need two screenshots, and then I'd like, like, one person to read it before Friday
>
> **You paste:** Quick note for the team: the welcome guide is nearly done. I still need two screenshots, and I'd like one person to read it before Friday.

*An invented example, with cleanup on.*

## Get started

1. **Install it.** From the [latest release](https://github.com/alexander-north/x-talk/releases/latest), get the `x64-setup.exe` file for Windows or the `aarch64.dmg` file for Mac.
2. **Add a key.** Open **Settings → API Keys**. If you're not sure which provider to use, start with OpenAI: it's already selected, and one key covers dictation and cleanup.
3. **Talk.** Press **Ctrl+Alt+Space** (**Control+Option+Space** on a Mac), speak, and press it again.
4. **Paste.** Your transcript is on the clipboard. On Windows, **Settings → Delivery and Sounds → Paste automatically at cursor** can do this step for you.

For cleanup, turn on **Settings → Transformation**. Meetings need an AssemblyAI key and an OpenAI key. The [guide](https://alexander-north.github.io/x-talk/guide/) covers these, live preview, shortcuts and troubleshooting.

**Expect a security warning the first time.** The Windows installer isn't publisher-signed, and the Mac app isn't notarized by Apple. Download only from this project's Releases page, and leave SmartScreen and Gatekeeper on. The guide shows [how to open it safely](https://alexander-north.github.io/x-talk/guide/#install).

Mac support is new and has been checked on one Mac. Bluetooth headsets, switching devices during a meeting, imports and in-app updates still need testing there. Windows is tested on Windows 10; Windows 11 hasn't had its own hardware test.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/images/brief-dark.webp">
  <img src="site/images/brief-light.webp" width="620" alt="A meeting brief titled Spring planting plan, with a summary, topics and timestamps under an audio player">
</picture>

## Your keys, your data

x-talk runs on your computer, but it isn't an offline transcriber. The providers you choose do the transcription and cleanup, and their prices, privacy and retention rules apply.

| | |
|---|---|
| **Transcription** | OpenAI, ElevenLabs, AssemblyAI, Deepgram or OpenRouter |
| **Cleanup** | OpenAI, Anthropic or OpenRouter |
| **Meetings** | AssemblyAI for the transcript, OpenAI for the brief |
| **Recordings and text** | `%LOCALAPPDATA%\com.xander.xtalk` on Windows, `~/Library/Application Support/com.xander.xtalk` on a Mac |
| **API keys** | Windows Credential Manager, or your login keychain on a Mac |

- Cleanup sends the transcript and your prompt to its provider. Deleting a recording in x-talk doesn't delete a copy a provider already has.
- By default, x-talk keeps the audio of your latest 100 dictations and 50 meetings. Text stays until you delete it.
- Diagnostic logs are on by default, stay on your computer, and leave out keys, audio, text and filenames. Turn them off in **Settings → General**. Review logs before sharing them.
- OpenAI, ElevenLabs and the meeting workflow have been tested with the live services. The other providers haven't had a full live test yet.

## Search your history

Search **Transcripts** for words in a dictation or its cleaned text. Search **Meetings** across titles, briefs and full transcripts. Select a matching speaker and timestamp to jump to that turn.

For related ideas, choose **Settings → General → Semantic search** and download the optional English model (31 MB). Search runs locally. Direct matches appear first, followed by suggestions marked **Related**. No assistant setup is required.

## Connect a local AI assistant

In **Settings → MCP**, choose **Connect** beside Codex, Claude Desktop or Claude Code. Quit the assistant, review the file and choose libraries, then select **Grant access and configure**. Reopen the assistant. For custom setups, **Other MCP client** provides private JSON or Codex TOML. Leave x-talk running in the tray. **Revoke** stops new reads. When reconnecting, confirm replacement of an inactive entry if prompted. Clients can retain results and forward them to a hosted model.

Ask “What history can you search?” for a coverage summary, or ask for the dictations around a result. Assistants can read short records in batches. Try “Find my five longest dictations from last week” or “How often did I say ‘um’ per thousand words?” Search checks both your dictation transcript and its current cleaned output. Each recording appears once. Ask for the transcript alone to verify what was said. See the [local assistant guide](docs/MCP.md) for examples and troubleshooting. In **Manage speakers**, choose **This is me** for personal meeting searches. Access includes titles and saved originals, even after edits. Open a transcript to view or delete its original. From this version onward, x-talk keeps the first successful transcription it receives per dictation until you delete it, the entry or all dictations.

## Found something weird?

I'd love to hear about it. [Open an issue](https://github.com/alexander-north/x-talk/issues), tell me what happened, and what you expected instead. Something feeling confusing is useful feedback too. You don't need to write code to help.

Small fixes and ideas are welcome. For bigger changes, let's talk in an issue first. See [Contributing](CONTRIBUTING.md) for details, or [Security](SECURITY.md) to report a vulnerability privately.

## Build and test

<details>
<summary>Here to tinker? Start here.</summary>

**Windows:** use Node.js 24.11.1, Rust 1.93.1, Visual Studio 2022 C++ Build Tools/Windows SDK, Python 3.11+, and WebView2. Keep the Windows checkout on a Windows drive, such as `C:\dev\x-talk`.

Prepare the bundled media tools in WSL/Linux with Python, curl, make, pkg-config, and x86_64 MinGW GCC/G++ installed:

```sh
scripts/build-media.sh
```

With separate checkouts, copy the generated `src-tauri/binaries/ffmpeg.exe` and `ffprobe.exe` into the Windows checkout's same directory. Keep platform dependencies and build caches separate; see [Windows/WSL setup](docs/AGENT_WORKFLOW.md#wsl-and-windows-build-workflow).

From the Windows checkout:

```sh
npm ci
python scripts/generate-notices.py
npm run check
npm test
python -m unittest discover -s tests/release -v
cargo test --manifest-path src-tauri/Cargo.toml --features desktop --locked
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --features desktop,test-providers --all-targets --locked -- -D warnings
npm run desktop:dev
```

- `npm run desktop:ui`: native UI development with a separate persistent profile and simulated providers. The microphone, playback, and clipboard are real. See [UI development](docs/AGENT_WORKFLOW.md#native-ui-iteration).
- `npm run desktop:debug`: debug executable with the UI embedded.
- `npm run desktop:build`: Windows installer in `src-tauri/target/release/bundle/nsis/`, or on a Mac the app and disk image in `src-tauri/target/release/bundle/macos/` and `bundle/dmg/`.
- Linux core tests: `cargo test --manifest-path src-tauri/Cargo.toml --locked`, with system FFmpeg installed.

**Mac (Apple Silicon, macOS 14.2+):** install Xcode or just the Command Line Tools (`xcode-select --install`; any recent version), Rust via [rustup](https://rustup.rs) (the repository pins 1.93.1), Node.js 24.11.1, Python 3.11+, and [Homebrew](https://brew.sh) FFmpeg for development:

```sh
brew install ffmpeg
touch src-tauri/binaries/ffmpeg src-tauri/binaries/ffprobe
npm ci
python3 scripts/generate-notices.py
npm run check
npm test
cargo test --manifest-path src-tauri/Cargo.toml --features desktop --locked
npm run desktop:dev
```

The Tauri build needs files at the bundled tool paths; debug builds treat these empty placeholders as missing and use Homebrew's `ffmpeg`/`ffprobe` instead.

To build the real app, build the bundled media tools once (about five minutes; it replaces the placeholders), then package:

```sh
scripts/build-media.sh
npm run desktop:build
open src-tauri/target/release/bundle/macos/x-talk.app
```

`scripts/build-media.sh` builds `ffmpeg`/`ffprobe` from the checksum-verified FFmpeg source and records what it built in `src-tauri/binaries/media-build.json`; `desktop:build` and `desktop:debug` refuse any other tools (for example Homebrew's or the empty placeholders). Local builds are ad-hoc signed like the releases. Desktop end-to-end tests run on Windows only.

For isolated desktop acceptance without microphone or provider requests, run in PowerShell on Windows:

```powershell
cargo install tauri-driver --locked --version 2.0.5
./scripts/install-webdriver.ps1
npm run desktop:test-build
$env:XTALK_E2E_OFFLINE = '1'
npm run test:e2e
Remove-Item Env:XTALK_E2E_OFFLINE
```

The setup script downloads the driver matching WebView2. For real microphone, live provider, and installer tests, read [test modes and isolation](docs/AGENT_WORKFLOW.md#native-test-modes-and-isolation) first.

[Product behavior](SPEC.md) · [Agent workflow](docs/AGENT_WORKFLOW.md) · [Releasing](docs/RELEASING.md)

</details>

## License

[Apache 2.0](LICENSE) for original code, prompts, artwork, docs, and synthesized sounds, unless noted otherwise. Third-party dependencies keep their own licenses. See [NOTICE](NOTICE) for attribution and [Releasing](docs/RELEASING.md) for bundled notices and source archives. The license doesn't grant trademark rights or imply endorsement of forks.
