# Serashot

A Windows capture app for screenshots, region recordings, and quick sharing over SFTP.

![Serashot main window with upload history hidden](docs/screenshots/main.png)

## Capture and share

- **Screenshots:** capture a region or the display under your mouse. Click near a window edge to select the window, or drag to choose an area.
- **Region recording:** record an area to MP4 with optional system audio. An on-screen outline marks the recording area.
- **Image editor:** annotate captures with pen, lines, arrows, rectangles, text, number stamps, mosaic censoring, and a magnifier. Add rounded corners, shadows, perspective tilt, or pixel sorting.
- **Video editor:** preview a recording, trim its start and end on a shared timeline, and use frame stepping to fine-tune either boundary before finishing.
- **SFTP uploads:** upload captures to your server and copy the resulting public link. SSH key and agent authentication uses the Windows OpenSSH client; password authentication uses the bundled SFTP library.
- **Clipboard uploads:** use the main-window button or a hotkey to upload text, image data, or one file. Files retain their original name; text and images use the filename pattern.
- **File uploads:** drop files onto the main window to upload them using their original names.
- **Upload history:** preview supported files, copy links, or remove items locally or from the server. Choose between a list and a thumbnail grid.
- **Upload queue:** view pending and active uploads with progress, cancel them, and retry or remove failed uploads. Queue entries and local copies persist across restarts.
- **Tray and hotkeys:** keep Serashot running in the tray and configure shortcuts for region capture, full-screen capture, recording, and clipboard upload. Upload progress appears on the tray icon.

## Getting started

1. Launch Serashot and open **Settings**.
2. Under **General**, choose whether to open the image and video editors, save captures locally, and upload to SFTP.
3. To upload, open **SFTP** and enter the host, port, username, authentication details, remote directory, and public URL. You can import a compatible SFTP JSON configuration and use **Test upload** before saving.
4. Set your shortcuts under **Hotkeys**. Use a capture button or shortcut to take a screenshot. For recording, select an area and press **Start**.

Closing the main window leaves Serashot running in the tray. Double-click the tray icon to reopen it, or right-click it and choose **Quit** to exit. Click the upload count in the main window to hide history behind placeholders; click it again to restore the view.

## Uploads and filenames

Set the public URL to the web-accessible base URL corresponding to your remote directory. After an upload, Serashot appends the filename to that URL and copies the resulting link to the clipboard.

Under **Settings → Filenames**, each character in the pattern generates one random character:

| Character | Generates |
| --- | --- |
| `L` | Uppercase or lowercase letter |
| `A` | Uppercase letter |
| `a` | Lowercase letter |
| `9` | Digit |
| `*` | Letter or digit |

For example, `L9L9` can produce `a7B2.png`. The extension is added automatically. SFTP buffer sizes and the number of automatic retry attempts are configurable under **Settings → Upload**.

The main window shows the full upload queue, including progress and controls for cancelling, retrying, or removing entries. Files smaller than 2 MiB can upload over a second connection while another upload is active. The queue keeps local copies so failed or interrupted uploads can be retried after restarting Serashot. After a restart, retry waiting or interrupted uploads manually; check the server first if an upload may have completed before it was interrupted. A local copy that was interrupted while being prepared must be removed and added again.

Settings and upload history are stored locally using Windows data protection. Password connections use Serashot’s saved host-key checks. Key and agent connections use Windows OpenSSH with strict host-key checking: the server must already be trusted in your OpenSSH `known_hosts` file. Load passphrase-protected keys into Windows `ssh-agent` before uploading. Keep exported configuration files and private keys out of version control.

## Build from source

### Requirements

- Windows x64 and the Microsoft Edge WebView2 runtime.
- Rust and Cargo with the `x86_64-pc-windows-msvc` toolchain.
- Visual Studio or Visual Studio Build Tools with **Desktop development with C++**, MSBuild, the MSVC x64 tools, a Windows SDK, and the **C++ ATL** component for the installed toolset.

The build script uses `vswhere` to locate a Visual Studio installation with the required components and builds the bundled native recorder with MSBuild. Frontend assets are included in the repository; there is no separate frontend build step.

### Build

From the repository root:

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --release --locked
```

The executable is written to `src-tauri\target\release\serashot.exe`.

### Tests

Run the regular tests with `cargo test --locked` from `src-tauri`. If Cargo cannot find the linker, open a fresh x64 Native Tools Command Prompt for the Visual Studio installation with the C++ and ATL components, then run the build or tests there. This also avoids using stale compiler paths left by an older developer prompt.

The ignored native recording tests exercise real desktop recordings with and without audio. They need an interactive Windows desktop, an audio output device, and `ffmpeg` and `ffprobe` on `PATH`; those tools are only required for the tests, not for running Serashot. The tests capture a small area of the display under the cursor and play a system sound. Run them sequentially with:

```powershell
cargo test --locked native_recording_ -- --ignored --test-threads=1 --nocapture
```

## Technology

Serashot is built with Tauri and Rust. Region recording uses ScreenRecorderLib, DirectX Desktop Duplication, WASAPI, and Windows Media Foundation; video trimming uses Windows Media Editing. SFTP uses libssh2 for password connections and Windows OpenSSH for key or agent connections. The ScreenRecorderLib license is included in [`src-tauri/vendor/screen-recorder-native/LICENSE`](src-tauri/vendor/screen-recorder-native/LICENSE).

Recording uses software video encoding by default to avoid hardware encoder compatibility issues. This can use more CPU, especially at higher resolutions and frame rates.
Region recording currently requires Windows 10 version 2004 (build 19041) or newer for the capture-excluded recording outline.
