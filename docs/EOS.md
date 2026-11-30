# Epic Online Services (optional relay and lobbies)

Status: **planned, not implemented.** This page records the design and what is
needed to build it.

## Why

EOS provides free NAT traversal with a relay fallback and lobbies, so players
behind strict NATs could join each other without port forwarding.

## Design

* An opt-in cargo feature `eos` on `corrosion_client` and `corrosion_server`.
  The default build stays 100% free software and needs no Epic account.
* A renet transport that moves packets over `EOS_P2P_SendPacket` /
  `EOS_P2P_ReceivePacket`, in the same way `renet_steam` does for Steam. The
  game protocol is unchanged, so only the transport layer differs.
* Players are identified by an EOS Product User ID (device-ID login, no Epic
  account required). Direct IP and playit.gg keep working without EOS.
* FFI through the `eos-sys` crate (MIT/Apache bindings to the C SDK).
* Legal: the linking exception in `LICENSE-EXCEPTIONS.md` permits conveying
  builds that link the proprietary SDK.

## Platform support (checked 2026-11-30)

Epic's [Platforms Supported](https://dev.epicgames.com/docs/epic-online-services/platform-support)
page lists Linux as **Fully-Supported** (tested, documented, technical support):
any distribution with glibc >= 2.17; x86_64 for SDK >= 1.11 and ARM64 for SDK >= 1.16.4.
The [Linux page](https://dev.epicgames.com/docs/epic-online-services/platforms/linux)
lists no excluded interfaces apart from the Social Overlay on ARM64. Shared
libraries: `libEOSSDK-Linux-Shipping.so` (x64), `libEOSSDK-LinuxArm64-Shipping.so` (ARM64).
ARM64 support also lets a dedicated server use EOS on an Oracle free-tier VM.

## What the maintainer must do

1. Create a free organisation and product in the Epic Developer Portal and
   download the **EOS SDK** (requires login and accepting Epic's licence).
2. Provide a client ID and secret to official builds as environment variables
   at build time. Never commit them to the public repository.
3. Verify P2P with relays between two Linux machines before shipping.

## Build (once implemented)

```sh
EOS_SDK_DIR=/path/to/EOS-SDK cargo build --release --features eos
```
