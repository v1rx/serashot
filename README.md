# Serashot

A Windows screenshot and region-recording app with an image editor, configurable hotkeys, and optional SFTP uploads.

## Features

- Capture a region or the full display under the mouse. Region capture can also select a window by clicking near its edge.
- Record a selected region as MP4, with optional system audio. The selected region is outlined during recording.
- Annotate screenshots in a separate editor with pen, lines, arrows, rectangles, text, number stamps, mosaic censoring, and a magnifier. The editor also includes rounded corners, shadows, perspective tilt, and pixel sorting.
- Copy an image to the clipboard, save captures locally, or upload to SFTP and copy the resulting public link.
- Upload clipboard text, image data, or a single file using a configurable hotkey. Files retain their original names; text and images use the filename pattern.
- Browse recent uploads in a list or thumbnail grid, copy links, preview supported media, and remove entries or delete remote files.
- Run in the system tray, with configurable hotkeys, upload progress, and optional sound or custom notifications.

## Getting started

1. Launch Serashot and open **Settings**.
2. In **General**, choose whether screenshots open in the editor, whether captures are saved locally, and whether they are uploaded to SFTP.
3. If uploading, open **SFTP** and enter the server, credentials, remote directory, and public URL. You can import a compatible SFTP JSON configuration and use **Test upload** to check it. Save the settings when finished.
4. Configure shortcuts under **Hotkeys**, then use the capture buttons or your shortcuts. Screenshots can be edited before finishing; for a region recording, choose the area and press **Start**.

Closing the main window keeps Serashot running in the tray. Double-click the tray icon to reopen it, or right-click the icon and choose **Quit** to exit. Click the upload count in the main window to temporarily replace history with placeholders; click it again to restore the history view.

## SFTP and filenames

Set the public URL to the web-accessible base URL that corresponds to the remote directory. After an upload, Serashot appends the filename and copies the resulting link to the clipboard. The application uses its bundled SFTP implementation; a separate SFTP client is not required.

Configure generated filenames under **Settings → Filenames**. Each pattern character generates one random character:

| Character | Result |
| --- | --- |
| `L` | Uppercase or lowercase letter |
| `A` | Uppercase letter |
| `a` | Lowercase letter |
| `9` | Digit |
| `*` | Letter or digit |

For example, `L9L9` can produce `a7B2.png`. Extensions are added automatically. Upload buffer sizes can be changed under **Settings → Upload**.

Settings and upload history are stored locally using Windows data protection. SFTP host keys are remembered on the first connection; subsequent connections are rejected if the key changes. Keep exported configuration files and private keys out of version control.

## Build from source

Requirements:

- Windows with the Microsoft Edge WebView2 runtime.
- Rust and Cargo with the Windows MSVC toolchain.
- Visual Studio or Build Tools with MSBuild, the C++ desktop tools, Windows SDK, and the C++ ATL component. The build script uses `vswhere` to locate an installation with ATL and builds the bundled native recorder for x64.

From the repository root:

```powershell
cd src-tauri
cargo build --release
```

The executable is created at `src-tauri\target\release\serashot.exe`. The repository contains the frontend assets and the native recorder source; no separate frontend build step is required.

## Technology

Serashot uses Tauri and Rust. Region recording uses ScreenRecorderLib, DirectX Desktop Duplication, WASAPI, and Windows Media Foundation; SFTP uses libssh2. ScreenRecorderLib's license is included with its source under `src-tauri/vendor/screen-recorder-native/LICENSE`.
