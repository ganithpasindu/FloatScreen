# Float Screen

Turn your Android device into a wireless secondary display for Windows.

Float Screen is a wireless virtual display system that allows Android phones and tablets to function as secondary monitors for Windows PCs. It uses a Windows indirect display driver and an H.264 streaming pipeline to transmit display content over a local network.

Developed and maintained by **Ganith Pasindu**.

## Overview

Float Screen consists of four main components:

- **Android Client:** Discovers the Windows host, sends display commands, and decodes incoming H.264 video.
- **Desktop Host:** A Rust and Slint application responsible for display management, video streaming, and desktop integration.
- **Virtual Display Driver:** A Windows UMDF / IddCx indirect display driver that exposes virtual monitors to Windows.
- **Driver Installer:** A Rust utility that manages driver installation, removal, and status verification.

The system supports local Wi-Fi and LAN connections.

## Features

### Virtual Display Management
- Create and remove virtual displays.
- Support up to five virtual display slots.
- Configure display resolution and refresh rate.
- Enable and disable virtual displays.

### Wireless Streaming
- H.264 video streaming over UDP.
- Packet fragmentation and reassembly.
- Keyframe recovery support.
- Connection monitoring and stream statistics.
- Local network communication.

### Device Discovery and Control
- Automatic host discovery using mDNS.
- Manual IP address connection.
- Android-to-Windows display control.
- Display session management.

### Windows Integration
- System tray support.
- Background operation.
- Windows startup configuration.
- Driver installation and removal.
- Application update support.

## Architecture

```text
+-----------------------------+
| Android Device              |
|                             |
| Kotlin / Jetpack Compose    |
| H.264 MediaCodec Decoder    |
| mDNS Discovery              |
+--------------+--------------+
               |
               | UDP (Control + Video)
               v
+--------------+--------------+
| Windows Host                |
|                             |
| FloatScreen.exe             |
| Rust + Slint                |
|                             |
| Display Management          |
| Video Streaming             |
| Session Management          |
| System Tray                 |
+--------------+--------------+
               |
               | IOCTL / Shared Textures
               v
+--------------+--------------+
| GPDisplayDriver             |
|                             |
| UMDF / IddCx                |
| Windows Virtual Display     |
+-----------------------------+

Project Structure
FloatScreen/
├── Android/
│   ├── app/
│   ├── build.gradle.kts
│   └── settings.gradle.kts
├── Desktop/
│   ├── src/
│   ├── Cargo.toml
│   └── Cargo.lock
├── GPDisplay Driver/
│   ├── Driver.cpp
│   ├── Driver.h
│   ├── SwapChainProcess.cpp
│   ├── SwapChainProcess.h
│   ├── GPDisplayIoctl.h
│   ├── GPDisplayDriver.inf
│   └── GPDisplayDriver.vcxproj
├── Ouput files/
│   ├── Driver Installer/
│   │   ├── src/
│   │   ├── Cargo.toml
│   │   └── Cargo.lock
│   └── FloatScreen.iss
├── docs/
│   ├── architecture.md
│   ├── installation.md
│   └── troubleshooting.md
├── .gitignore
├── LICENSE
└── README.md

> Note: Local/ignored folders such as key/, Display Driver Control/, Desktop/target/, GPDisplay Driver/certs/, GPDisplay Driver/x64/, and compiled binaries (.apk, .exe) are intentionally excluded from Git.
> 
Requirements
Windows
 * Windows 10 / 11 (64-bit).
 * Rust toolchain.
 * Visual Studio with C++ development tools.
 * Windows Driver Kit (WDK).
 * Windows SDK.
 * Inno Setup (for installer builds).
Android
 * Android Studio.
 * Android SDK.
 * Kotlin.
 * Gradle.
Network
 * Windows PC and Android device connected to the same local network.
 * UDP communication permitted by the network and Windows Firewall.
Build Instructions
1. Build the Virtual Display Driver
Open GPDisplay Driver/GPDisplayDriver.vcxproj (or GPDisplay.sln) in Visual Studio:
 * Configuration: Release
 * Platform: x64
 * Ensure the driver is properly signed before installation.
2. Build the Driver Installer
cd "Ouput files/Driver Installer"
cargo build --release
.\target\release\Driver_Installer.exe status

3. Build the Desktop Host
cd Desktop
cargo build --release
.\target\release\FloatScreen.exe

4. Build the Android Client
 * Open Android/ in Android Studio.
 * Sync the Gradle project.
 * Select the Android device.
 * Build and install the application.
5. Build the Windows Installer
 * Open Ouput files/FloatScreen.iss.
 * Compile using the Inno Setup IDE or ISCC.
 * Verify all application, driver, certificate, and asset paths before compiling.
Installation
 * Install Float Screen on the Windows PC using the Windows installer.
 * Install the Android application.
 * Connect both devices to the same Wi-Fi or LAN.
 * Open Float Screen on both devices.
 * Discover the Windows host automatically or enter its IP address manually.
 * Create a virtual display.
 * Start the streaming session.
Driver Installation and Security
The virtual display driver requires appropriate Windows driver signing and installation permissions.
 * Development: Use a properly configured test-signing environment, trust development certificates only when appropriate, and verify driver package integrity.
 * Installation: Run driver installation with administrator privileges.
 * Distribution: Use a compliant production driver-signing process for public releases.
Troubleshooting
| Problem | Possible Solution |
|---|---|
| Driver fails to load | Check driver signing, WDK build output, and Device Manager. |
| Android cannot discover PC | Check mDNS availability and network connectivity. |
| Video does not appear | Verify UDP connectivity and streaming session state. |
| Connection drops | Check Wi-Fi stability and firewall configuration. |
| Build errors | Verify Rust, Android SDK, Visual Studio, and WDK versions. |
| Installer fails | Verify administrator permissions and installation paths. |
Development Status
Float Screen is a multi-component Windows and Android project. Features and compatibility should be verified against the actual source code and tested builds before each release.
License
This project is licensed under the Apache License 2.0. See the LICENSE file for details.
Author
Ganith Pasindu — Developer and maintainer of Float Screen.
