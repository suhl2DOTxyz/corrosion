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

## Blockers / what the maintainer must do

1. Confirm that the EOS **P2P interface works on Linux** with a current SDK.
   Epic's public docs do not list it and an old third-party note says
   "untested". If it does not work on Linux, drop this plan.
2. Create a free organisation and product in the Epic Developer Portal and
   download the **EOS SDK for Linux** (requires login and accepting Epic's licence).
3. Provide a client ID and secret to official builds as environment variables
   at build time. Never commit them to the public repository.

## Build (once implemented)

```sh
EOS_SDK_DIR=/path/to/EOS-SDK cargo build --release --features eos
```
