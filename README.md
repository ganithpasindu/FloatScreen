# Float Screen

**Turn your Android device into a wireless secondary display for Windows.**

Float Screen is a wireless virtual display solution that transforms Android phones and tablets into secondary monitors for Windows PCs. It combines a Windows indirect display driver with a hardware-accelerated H.264 video streaming pipeline to deliver desktop display content to Android devices over a local network.

Designed to provide a practical wireless multi-monitor experience, Float Screen integrates virtual display management, real-time video streaming, device discovery, and Windows desktop functionality into a unified system.

**Developed and maintained by Ganith Pasindu.**

---

## Overview

Float Screen is built around four core components:

- **Android Client:** Discovers Windows hosts, manages display sessions, sends control commands, and decodes incoming H.264 video streams.
- **Desktop Host:** A Rust and Slint application that manages virtual displays, handles communication, and coordinates video streaming.
- **Virtual Display Driver:** A Windows UMDF / IddCx indirect display driver responsible for creating and managing virtual monitors.
- **Driver Installer:** A dedicated Rust utility for installing, removing, and verifying the virtual display driver.

The system communicates over local Wi-Fi or LAN networks, allowing Android devices to operate as wireless extensions of a Windows desktop.

## Features

### Virtual Display Management

- Create and remove virtual monitors dynamically.
- Support up to five virtual display slots.
- Configure display resolutions and refresh rates.
- Enable and disable individual virtual displays.
- Manage display sessions from the Android client or Windows host.

### Wireless Video Streaming

- Real-time H.264 video streaming over UDP.
- Custom packet fragmentation and reassembly.
- Keyframe request and recovery mechanisms.
- Continuous display frame transmission.
- Connection monitoring and streaming statistics.
- Local network communication for reduced network overhead.

### Device Discovery and Communication

- Automatic Windows host discovery using mDNS.
- Manual connection through IP addresses.
- Android-to-Windows remote display control.
- Bidirectional communication between connected devices.
- Display session and connection state management.

### Windows Desktop Integration

- Windows system tray integration.
- Background application operation.
- Windows startup configuration.
- Virtual display driver installation and removal.
- Application update support.

## System Architecture

Float Screen uses a multi-layer architecture that separates virtual display management, frame capture, video encoding, network transmission, and Android-side decoding.

```text
+----------------------------------+
|          ANDROID DEVICE          |
|                                  |
|     Kotlin / Jetpack Compose     |
|                                  |
|       H.264 MediaCodec           |
|          Decoder                 |
|                                  |
|        mDNS Discovery            |
|                                  |
+----------------+-----------------+
                 |
                 |
       Local Network (UDP)
        Control + Video
                 |
                 v
+----------------+-----------------+
|          WINDOWS HOST            |
|                                  |
|          FloatScreen.exe         |
|                                  |
|           Rust + Slint           |
|                                  |
|      Display Management          |
|      Frame Capture               |
|      H.264 Encoding              |
|      Network Streaming           |
|      Session Management          |
|      System Tray                 |
|                                  |
+----------------+-----------------+
                 |
                 |
          IOCTL / IPC
                 |
                 v
+----------------+-----------------+
|       GPDisplayDriver            |
|                                  |
|            UMDF / IddCx          |
|                                  |
|      Windows Indirect Display    |
|                                  |
|       Virtual Monitor Output     |
|                                  |
+----------------------------------+
```

## Requirements

### Windows

- Windows 10 or Windows 11 (64-bit).
- Rust toolchain and Cargo.
- Visual Studio with C++ development tools.
- Windows Driver Kit (WDK).
- Windows SDK.
- Inno Setup (required for installer builds).

### Android

- Android Studio.
- Android SDK.
- Kotlin development environment.
- Gradle.

### Network

- Windows PC and Android device connected to the same local network.
- UDP communication permitted by the network.
- Appropriate Windows Firewall permissions.

## Build Instructions

### 1. Build the Virtual Display Driver

Open the driver solution or project in Visual Studio:

`GPDisplay Driver/GPDisplay.sln`

Alternatively, open:

`GPDisplay Driver/GPDisplayDriver.vcxproj`

Configure the build:

- Configuration: `Release`
- Platform: `x64`

Build the driver and verify that the generated driver package is complete.

Ensure that the driver package has an appropriate signature before installation.

### 2. Build the Driver Installer

Navigate to the driver installer project directory and execute:

```powershell
cargo build --release
```

Check the driver installation utility:

```powershell
.\target\release\Driver_Installer.exe status
```

### 3. Build the Windows Desktop Host

Navigate to the desktop host project directory and execute:

```powershell
cargo build --release
```

Launch the application:

```powershell
.\target\release\FloatScreen.exe
```

### 4. Build the Android Application

1. Open the `Android/` project directory in Android Studio.
2. Synchronize the Gradle project.
3. Select the appropriate Android build configuration.
4. Connect an Android device or start an emulator.
5. Build and install the application.

### 5. Build the Windows Installer

Open the Inno Setup script:

`Ouput files/FloatScreen.iss`

Compile the installer using the Inno Setup IDE or the Inno Setup command-line compiler (`ISCC`).

Before compiling, verify that all application binaries, driver packages, certificates, and required assets are available at their configured locations.

## Installation and Usage

1. Install Float Screen on the Windows PC.
2. Install the Android application.
3. Connect both devices to the same Wi-Fi or LAN network.
4. Launch Float Screen on Windows and Android.
5. Discover the Windows host automatically using mDNS or connect using its IP address.
6. Create a virtual display from the available display slots.
7. Configure the required resolution and refresh rate.
8. Enable the virtual display.
9. Start the streaming session and use the Android device as a secondary monitor.

## Driver Installation and Security

Float Screen uses a Windows indirect display driver, which requires appropriate driver installation permissions and a valid signing configuration.

**Development Environment**

- Use an appropriately configured Windows driver development environment.
- Use test-signed drivers only in authorized development environments.
- Verify driver package integrity before installation.
- Avoid trusting unknown or unverified certificates.

**Installation**

- Driver installation requires appropriate administrative privileges.
- Verify the driver installation status before starting a display session.
- Ensure that the installed driver package matches the intended Windows architecture.

**Production Distribution**

- Use Microsoft's applicable production driver-signing requirements.
- Distribute verified driver packages.
- Protect installation and update processes against unauthorized modifications.

## Troubleshooting

| Problem | Possible Solution |
|---|---|
| Driver fails to load | Verify driver signing, installation permissions, WDK build output, and Device Manager status. |
| Android cannot discover the Windows host | Check mDNS availability, network configuration, and firewall permissions. |
| Video stream does not appear | Verify UDP connectivity, display activation, and streaming session state. |
| Connection frequently drops | Check Wi-Fi stability, network congestion, and firewall configuration. |
| Virtual display cannot be created | Verify driver status and display configuration. |
| Build errors occur | Check Rust, Cargo, Android SDK, Visual Studio, WDK, and Gradle configurations. |
| Installer fails | Verify administrator permissions and configured installation paths. |

## Development Status

Float Screen is an actively developed, multi-component Windows and Android project.

Its functionality depends on the integration of the Windows virtual display driver, desktop host, Android client, and local network communication.

Compatibility, performance, and feature availability should be validated against the actual source code and tested builds before each release.

## Downloads

Download the latest version of Float Screen from the [GitHub Releases](https://github.com/YOUR_USERNAME/YOUR_REPOSITORY/releases) page.

All available releases, including Windows installers and Android application packages, can be found in the Releases section.

## License

This project is licensed under the **Apache License 2.0**.

See the [LICENSE](LICENSE) file for complete license information.

## Author

**Ganith Pasindu**

Developer and maintainer of Float Screen.

---
