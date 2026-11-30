# Epic Online Services (optional join codes)

Status: **working** (verified 2026-11-30 with SDK 1.20.0.3 and the product's
Dev sandbox credentials):

* `eos_check`: device-ID login creates the product user and prints the join code.
* `eos_tunnel_test`: two EOS identities exchanged 60/60 datagrams through EOS P2P,
  including 20 fragmented 1300-byte ones.
* `eos_join_check` against `corrosion-server --eos`: a real netcode game client
  joined by join code in 2.4 s and received the welcome, world state and snapshots.

The service re-logs in when EOS warns that the device token is about to expire.
For setup problems run with `CORROSION_EOS_VERBOSE=1` to see Epic's backend
errors (e.g. `invalid_client` means the client ID/secret pair is wrong).

## What it does

EOS gives players free NAT traversal with relay fallback, so friends can join a
hosted world without port forwarding. CORROSION uses EOS P2P purely as a
**tunnel for its normal netcode UDP traffic**:

```
game client --UDP--> [EOS bridge, joiner] ==EOS P2P==> [EOS bridge, host] --UDP--> game server
```

* The game protocol, connect requests, identities and the server are unchanged.
  netcode runs in unsecure mode, so it accepts the bridge's loopback addresses.
* Each player logs in with an anonymous **device ID** (Connect interface; no
  Epic account). Their Product User ID (32 hex characters) is the **join code**,
  shown as `ABCD-EF01-…`.
* EOS P2P packets carry at most 1170 bytes while netcode packets reach ~1250
  bytes, so the bridge splits and reassembles datagrams (`frag.rs`). The
  integration test `join_through_a_fragmenting_relay_like_the_eos_bridge` runs
  the same relay logic over loopback UDP with real game traffic.
* Packets are sent unreliable/unordered; renet provides reliability as it does
  over UDP. Relays are allowed (`EOS_RC_AllowRelays`).

## Code

* `crates/corrosion_eos` — the only crate that uses `unsafe` (FFI only):
  * `ffi.rs`: hand-written declarations for the ~25 SDK functions used. Struct
    layouts are checked by a test against values printed by a C program
    compiled with the real headers.
  * `service.rs`: one thread owns the SDK (it is not thread-safe): init,
    device-ID login (creating the product user on first run), connection
    accept, and UDP ⇄ P2P forwarding for host and join modes.
  * `lib.rs`: credentials, join codes, and the small public API
    (`start`, `host`, `join`, `status`, `stop_session`).
* The SDK is **loaded at runtime** with `libloading`; nothing proprietary is
  linked at build time. Search order: `CORROSION_EOS_LIB`, next to the
  executable (also `lib/`, `../lib/`), `third_party/eos-sdk/SDK/Bin/`.
* Client: hosting with "Friends can join" also shares over EOS when
  `[hosting] eos = true` (default) and EOS is available. **Connect to server**
  accepts a join code instead of an address. Dedicated server: `--eos`.

## Setting up credentials (maintainer, once)

In the [Developer Portal](https://dev.epicgames.com/portal), product **corrosion**:

1. **Product Settings → SDK Download & Credentials**: copy the **Product ID**,
   the **Sandbox ID** and the **Deployment ID** (Live sandbox for releases,
   Dev for testing).
2. **Product Settings → Clients**: create a client with a client policy that
   allows the **Connect** (device ID login) and **P2P** features (the
   "GameClient" policy type does), then copy its **Client ID** and **Client
   Secret**.
3. Under **Epic Account Services** nothing is required (device-ID login does not
   use Epic accounts).
4. Run `corrosion --eos-setup` and paste the five values into
   `~/.config/corrosion/eos.toml`, or set `CORROSION_EOS_PRODUCT_ID`,
   `CORROSION_EOS_SANDBOX_ID`, `CORROSION_EOS_DEPLOYMENT_ID`,
   `CORROSION_EOS_CLIENT_ID` and `CORROSION_EOS_CLIENT_SECRET`.
5. `cargo run -p corrosion_eos --example eos_check` should print a join code.

Official builds can bake the values in by setting those environment variables
at **build** time (`option_env!`). Never commit them: the repository is public.
Note that an EOS "client secret" in a game client is not truly secret (anyone
can extract it from the binary); Epic designs client policies with that in mind.

## Testing P2P

A device ID belongs to the OS user, so a second identity on one machine needs a
different `HOME` (credentials can stay where they are via `XDG_CONFIG_HOME`):

```sh
corrosion-server --eos                       # prints "EOS join code: ..."
HOME=/tmp/other XDG_CONFIG_HOME=$HOME/.config \
  cargo run -p corrosion_server --example eos_join_check -- <code>
```

In the game: host a world with "Friends can join" on, read the join code from
the pause menu, and on the other machine enter it in **Connect to server**.

## Legal

`LICENSE-EXCEPTIONS.md` grants permission to combine CORROSION with the EOS
SDK. The SDK itself must not be committed (`third_party/` is git-ignored);
distribute it beside the binary under Epic's licence.

## Platform support (checked 2026-11-30)

Epic's [Platforms Supported](https://dev.epicgames.com/docs/epic-online-services/platform-support)
page lists Linux as **Fully-Supported**: glibc >= 2.17; x86_64 (SDK >= 1.11) and
ARM64 (SDK >= 1.16.4). Libraries: `libEOSSDK-Linux-Shipping.so` (x64),
`libEOSSDK-LinuxArm64-Shipping.so` (ARM64), so a dedicated server on an Oracle
free-tier ARM VM can use EOS too.
