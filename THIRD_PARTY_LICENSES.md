# Third-Party Licenses

Cartridge itself is licensed under the GNU Affero General Public License v3.0 (AGPL-3.0, [LICENSE](LICENSE)). Distributed binaries statically link the following third-party component under its own license:

## libmgba (`third_party/mgba`)

- **Project:** mGBA — Game Boy Advance emulator
- **Upstream:** https://github.com/mgba-emu/mgba
- **Pinned version:** `0.10.5` (`26b7884bc25a5933960f3cdcd98bac1ae14d42e2`)
- **Copyright:** Jeffrey Pfau and mGBA contributors
- **License:** Mozilla Public License Version 2.0 (MPL-2.0)
- **Full license text:** [`third_party/mgba/LICENSE`](third_party/mgba/LICENSE)

### MPL-2.0 Compliance Notice

`libmgba` is used unmodified as a pinned git submodule (`third_party/mgba`). Under MPL-2.0 Section 3.1 and 3.2:
- Any modifications made to MPL-2.0 covered files under `third_party/mgba/` must remain licensed under MPL-2.0 and their source made available alongside distributed binaries.
- Cartridge files outside `third_party/mgba/` form a Larger Work under MPL-2.0 Section 3.3 (AGPL-3.0 is a Secondary License under MPL-2.0 Section 1.12) and remain licensed under AGPL-3.0.
- Desktop installers and release archives must include this notice and a copy of `third_party/mgba/LICENSE`.

## Recursive (`@fontsource-variable/recursive`)

- **Project:** Recursive Sans & Mono (variable typeface)
- **Upstream:** https://github.com/arrowtype/recursive (packaged via `@fontsource-variable/recursive`)
- **Copyright:** The Recursive Project Authors (Stephen Nixon / Arrow Type)
- **License:** SIL Open Font License 1.1 (OFL-1.1)
- **Usage:** Bundled offline in Cartridge's WebView assets per ADR-0006 (`docs/design-language.md`). No network font requests are made at runtime. The iPhone app ships the letters on its controller's keys as a picture (`ios/CartridgeKit/Sources/CartridgeKit/Look/key-marks.png`), not the font.
