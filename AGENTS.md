# AGENTS.md

## Repository Overview
Annex is an ultra-low-latency extended display system from **Windows 11 Pro** to **iPad Air 11-inch (M4)**:
- `windows-host/`: Rust Windows host (`annex-host.exe`) — GPU zero-copy DXGI capture, hardware HEVC (H.265) / H.264 encode (auto H.264 fallback), remote cursor streaming, USB-C (`usbmuxd`) and opt-in Wi-Fi streaming.
- `ipad-client/AnnexCore/`: Swift package — shared `AnnexWire v1` protocol, H.264 / HEVC Annex-B parsing, display profiles, input coordinate mapping.
- `ipad-client/AnnexDisplay/`: iPadOS app (`AnnexDisplay.xcodeproj`, scheme `AnnexDisplay`) — SwiftUI + VideoToolbox (H.264 / HEVC) + single-pass Metal client with remote cursor compositing.
- `scripts/`: Windows installer (`install.ps1`), uninstaller (`uninstall.ps1`), and Virtual Display Driver setup (`setup-vdd.ps1`).
- `docs/`: `protocol.md` (wire protocol spec) and `ai-build-guide.md` (end-to-end AI-assisted build & setup runbook).

## Build & Setup Workflow
When a user asks to **build, install, or set up Annex**, immediately detect the current OS and follow [`docs/ai-build-guide.md`](docs/ai-build-guide.md) step by step:
- **On Windows**: Execute Section 1 (`windows-host`) only.
- **On macOS**: Execute Section 2 (`ipad-client`) only.
- Never attempt to cross-compile Windows binaries on macOS or build the iPadOS app on Windows.

## Guidelines for Assisting Non-Technical Users
- Reply in the user's language (Japanese if asked in Japanese, English if asked in English).
- Avoid technical jargon; explain actions in plain everyday terms.
- Ask the user for **only one manual action at a time** (e.g., UAC approval, Apple Account sign-in, connecting/unlocking iPad, trusting computer, enabling Developer Mode, configuring Display Settings).
- Briefly explain **before** running commands that install system software or trigger administrator prompts (UAC / `sudo`).

## Safety & Repository Hygiene
- Do **not** edit `ipad-client/AnnexDisplay.xcodeproj/project.pbxproj` to hardcode a user's `DEVELOPMENT_TEAM` or `PRODUCT_BUNDLE_IDENTIFIER` when building via CLI; pass them as `xcodebuild` command-line overrides.
- Do **not** enable Wi-Fi mode automatically on Windows; keep the default safe mode (`USB-C` only, `--mode usb`) unless the user explicitly asks for Wi-Fi.
- Do not commit build artifacts or local signing values.

## Quick Verification Commands
- Windows host tests: `cargo test --manifest-path windows-host/Cargo.toml`
- Windows host release build: `cargo build --release --manifest-path windows-host/Cargo.toml`
- Shared Swift core tests (macOS): `swift test --package-path ipad-client/AnnexCore`
