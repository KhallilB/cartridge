# ADR-0019: A Paired Phone May Connect Over Private Networks and Approve Changes

## Status
Accepted (2026-12-24)

## Context
Cartridge listens on `127.0.0.1` only, and only its own window can approve a change ([ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md)). The iPhone app ([ADR-0018](ADR-0018-native-iphone-app-with-its-own-emulator.md)) has to fetch versions and approve changes at home and away. The premise that could fail: people will accept installing Tailscale to use it away from home.

## Decision
A phone the person has paired is a trusted caller of the runtime, over a separate listener that accepts only home-network and Tailscale addresses. It may make only the requests on a fixed list, and may approve only while the desktop's **Can approve changes** switch is on for that phone.

- **Off by default.** The listener runs only while a phone is paired or a pairing code is showing.
- **Address check first.** Other addresses are dropped before the TLS handshake. `100.64.0.0/10` counts only when the call arrives at the computer's own Tailscale address.
- **Both sides prove themselves.** TLS 1.3. The phone accepts one certificate, whose SHA-256 it read from the QR code. The computer accepts a random 256-bit key given to that phone, and stores only its hash.
- **Pairing works once.** The QR code holds a random 128-bit secret, valid for two minutes, one success or five wrong tries.
- **The runtime decides.** Phones get their own `CallerKind`. The runtime refuses anything not on the list, and says which suggestions can be approved on a phone.

The agent connection stays on `127.0.0.1` and is unchanged. Agents can't see, add or change phones.

## Options considered
- **Own encrypted link, over Tailscale when away (Chosen):** No open ports and no server of ours. The person installs a second app, which takes the phone's VPN slot.
- **A direct-connection library such as iroh (Rejected for now):** Nothing else to install. A large dependency on both sides that leans on public relays. The connection code is one replaceable part, so it can come later.
- **Open the agent connection to the network (Rejected):** Would give phones the agents' tools and agents a way in from the network.
- **An open router port or a hosted relay (Rejected):** Puts Cartridge on the public internet, or makes us run a service.

## Consequences
- New dependencies: `tokio-rustls`, `rcgen` and `mdns-sd`.
- The desktop is no longer unreachable from the network once a phone is paired.
- macOS asks for local network permission. Windows and Linux firewalls may block the listener.
- **Stay available** keeps the Mac awake on power. A closed lid can still put it to sleep.

## Soundness boundary
The address check is a second lock, not proof of who is calling. It does not catch a paired phone in the wrong hands. A suggestion the phone can't show in full can't be approved there, but nothing proves the person read what was shown.

## Threat model
Defends against other devices on the Wi-Fi or the internet, a copied or expired QR code, a replaced certificate, requests outside the list, and agents trying to approve through the phone link. Does not defend against a compromised computer, an unlocked stolen phone before it is removed, or someone who photographs the QR code and uses it first. The desktop shows the name of each phone that pairs.

## Non-goals
- Accounts, or sharing a project with other people.
- Alerts while the phone app is closed.
- Agents connecting from another computer.

## Revisit if
People other than the owner start using the app, Tailscale's free plan stops covering personal use, or a phone needs a request that isn't about playing or judging.

## Adoption
Pending step 3 of the specification. Will be owned by `src-tauri/src/phone/`.

## Validation
- **Planned:** A Rust test client that pairs, fetches, plays a note, approves and receives the next version. Tests for each attack in the threat model.
- **Executed:** A throwaway macOS client using Apple's Network framework connected over TLS 1.3 and WebSocket with a pinned certificate, and a wrong pin was refused. The server was not Rust, and it has not been tried on iOS.

## Links
- Amends [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md): who may approve, and local-only access.
- Specification: [Play, judge and approve from an iPhone](../superpowers/specs/2026-12-24-iphone-companion-design.md)
