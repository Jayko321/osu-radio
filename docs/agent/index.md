# Agent guide index

This is the source-grounded technical map shared by Codex and Claude. Start at
[AGENTS.md](../../AGENTS.md) for constraints and task routing. Technical facts
below describe the inspected repository; product direction comes from the user's
confirmed intentions. Neither source inspection nor a passing build implies
successful playback or validation on every target platform.

## Reading order

1. Read the shared entry point and this page when entering the project.
2. Read approved [architecture](architecture.md), then only the relevant component guide: [scanner](scanner.md),
   [frontend](frontend.md), [database](database.md), or [backend](backend.md). Follow its source/test links
   before editing an affected behavior.
3. Use [development](development.md) for environment requirements, scoped
   commands, verification selection, troubleshooting, and upstream documentation.
4. For GUI or scanner implementation work, follow the linked
   [GUI](../../.agents/skills/osu-radio-gui/SKILL.md) or
   [scanner](../../.agents/skills/osu-radio-scanner/SKILL.md) procedure. For a
   findings-only pre-commit review, use [cr](../../.agents/skills/cr/SKILL.md).
   Claude follows the same files through [CLAUDE.md](../../CLAUDE.md).

## Component map

The [workspace manifest](../../Cargo.toml) lists the Rust 2024 packages and shared
Tokio runtime dependency. The helper is a separate .NET project.

| Component | Responsibility and source entry | Change here when |
| --- | --- | --- |
| `radio-core` | [Source markers](../../crates/radio-core/src/lib.rs) and [import types](../../crates/radio-core/src/import_types.rs) | Changing source-neutral data without I/O or persistence. |
| `radio-scanner` | [Reader dispatch](../../crates/radio-scanner/src/lib.rs), [discovery](../../crates/radio-scanner/src/discovery/mod.rs), [lazer reader](../../crates/radio-scanner/src/lazer/scanner.rs), [stable reader](../../crates/radio-scanner/src/stable/mod.rs) | Changing discovery or transforming a source into domain output. |
| Realm helper | [.NET producer](../../tools/osu-lazer-realm-parser/Program.cs) | Changing Realm extraction or its NDJSON protocol. Coordinate with parser/domain types. |
| `osu-radio-cli` | [Commands](../../apps/osu-radio-cli/src/commands/mod.rs), [arguments](../../apps/osu-radio-cli/src/types.rs) | Changing development-harness argument/output wiring. Keep reusable behavior in crates. |
| `osu-radio-server` | [Startup](../../apps/osu-radio-server/src/main.rs), [routes](../../apps/osu-radio-server/src/routes/mod.rs) | Changing backend orchestration, HTTP translation or hosting. See the database and backend contracts. |
| `radio-services` | [Shared handle and model services](../../crates/radio-services/src/lib.rs) | Persisted-model access and transactional workflows for server and CLI. |
| `radio-db` | [Package boundary](../../crates/radio-db/Cargo.toml) | [Repositories, SQL and persistence constraints](database.md). |
| `radio-protocol` | [Shared wire DTOs](../../crates/radio-protocol/src/lib.rs) | Changing HTTP request/response shapes shared by server and client (`serde` + optional `openapi`). |
| `osu-radio-player` | [Local player](../../crates/osu-radio-player/src/lib.rs) | Local MP3, Ogg/Vorbis and WAV decoding/output, transport, seek, session volume and tempo/pitch processing; no source IDs or HTTP. |
| `osu-radio-client` | [Public facade](../../crates/osu-radio-client/src/lib.rs), [session](../../crates/osu-radio-client/src/session.rs), [controller](../../crates/osu-radio-client/src/controller.rs), [view models](../../crates/osu-radio-client/src/view_models/mod.rs) | Changing reusable frontend communication, supervision or toolkit-free UI state. |
| `osu-radio-media-controls` | [Contract](../../crates/osu-radio-media-controls/src/lib.rs), [lifecycle](../../crates/osu-radio-media-controls/src/lifecycle.rs), [MPRIS](../../crates/osu-radio-media-controls/src/linux/mod.rs), [SMTC](../../crates/osu-radio-media-controls/src/windows/mod.rs) | Translating local system media APIs and managing native resources; playback rules stay in the client. |
| `osu-radio-qt` | [Rust launch/adapter](../../apps/osu-radio-qt/src/main.rs), [QML shell](../../apps/osu-radio-qt/qml/Main.qml) | Live Qt Songs/Playlists/Settings tabs; adapts `AppController` snapshots and commands. Smoke probes are opt-in via `--features smoke-probes`. |

## Architecture

Solid arrows show current calls, data flow, or dependency boundaries. Dashed
arrows show intended future capabilities; they are not implemented paths.

```mermaid
flowchart LR
    Qt["Qt/QML panels and adapters"] --> Client["Toolkit-free client: TrackCache, VMs and controller"]
    Client -->|"HTTP via radio-protocol; local child by default or existing server"| Server["Backend: routes and services"]
    Server --> Services["radio-services: model services and transactions"]
    Services -->|"folder discovery"| Scanner["Scanner: discovery and source readers"]
    Services --> DB["radio-db: repositories and constraints"]
    CLI --> Services
    CLI["Development CLI"] -->|"scan / import"| Scanner
    Scanner -->|"discovery reads"| Local["Local osu! installations"]
    Scanner -->|"launch / NDJSON"| Helper["C# Realm helper"]
    Helper -->|"read Realm and resolve file references"| Local
    Core["radio-core: markers and import types"] --> Scanner
    Server -->|"playback assignments; source bytes by ID"| Client
    Client -->|"temporary file"| Audio["Local audio player and output"]
    Client <-->|"snapshots / events"| Media["Local MPRIS / SMTC adapters"]
    Server -.-> Hosted["Future hosted sources: undecided"]
```

Persistence workflows are described in [database](database.md). The backend boundary owns
source-file access, source reading, persistence and audio serving; reusable
scanner/domain pieces also support the development CLI. The frontend talks
through the toolkit-free client. A replacement toolkit or hosting mechanism must
preserve these responsibilities without inheriting Qt or subprocess hosting
as a permanent platform requirement.

## Capability status

“Implemented” means confirmed in source, not newly exercised on all platforms.
Tests and their limits are linked in the component guides.

| Capability | Status | Evidence / boundary |
| --- | --- | --- |
| Stable and lazer installation discovery | Implemented | [Scanner tiers/options](scanner.md); scoped roots, filters, limits, relocation and cancellation limitations. |
| Lazer metadata import through Realm | Implemented | [Scanner/helper protocol](scanner.md); output is materialized, source audio is referenced. Real-library compatibility is separate from fake-helper tests. |
| Stable metadata import | Implemented | [Native reader](../../crates/radio-scanner/src/stable/mod.rs), [format/media tests](../../crates/radio-scanner/src/stable/tests.rs); current and legacy layouts, configured Songs directories and artwork. Real-library and Windows validation remain separate. |
| Local audio file resolution | Implemented as references | [Lazer helper](../../tools/osu-lazer-realm-parser/Program.cs), [stable media mapping](../../crates/radio-scanner/src/stable/media.rs); resolving a path is not playback or serving audio. |
| Client session, child supervision, HTTP wrappers | Implemented | [Frontend](frontend.md), [backend](backend.md); readiness output is a protocol, see backend API contracts. |
| Optional OpenAPI/Scalar build | Implemented | [Backend](backend.md); both documentation feature states need verification. |
| Songs/settings tabs, library selection, window actions | Implemented UI bindings | [Frontend interaction table](frontend.md#implemented-interactions-and-placeholders). Source binding is not cross-platform interaction validation. |
| Songs search | Implemented | Server text search with field conditions and phrases through the shared controller, 200 ms debounce. See [frontend](frontend.md). |
| Qt Settings search | Implemented | Local case-insensitive substring filtering by section titles/current setting names, conditional rows and empty state. See [frontend](frontend.md#qt-frontend). |
| Track sorting and listening dates | Implemented | Shared session sort for library/search/playlists offers imported osu! play dates and separate source-keyed osu!radio listening history. See [frontend](frontend.md#track-sorting-and-listening-dates) and [database](database.md#listening-history). |
| Library and folder settings | Implemented | [Frontend](frontend.md); server rows, bounded artwork loading, optional durations, folder dropdown, Qt staged discovery/import/removal. Selection is presentation only. |
| Server playback queue, transport, seeking and volume | Implemented | [Database](database.md), [backend](backend.md), [frontend](frontend.md); persisted queue and token-bound assignments, client downloads and plays locally. Seeking and audio output remain local; volume preferences are persisted. |
| Individual track volume | Implemented | Absolute source-keyed overrides, retained mode/global settings, pre-play assignment volume and Qt controls; see [frontend](frontend.md#individual-track-volume) and [database](database.md#audio-volume-settings). |
| Adjustable speed and pitch (DT/HT/NC) | Implemented in source; acceptance pending | Source-keyed profiles, global/individual mode, pre-play parameters, live edits, speed-aware time and integrations; see [frontend](frontend.md#adjustable-speed-and-pitch), [database](database.md#audio-mods) and [backend](backend.md#audio-mods-http-contract). Linux automated checks only: listening, native F1/D/E, Windows build/runtime and real MPRIS/SMTC/Discord remain unverified. |
| User playlists of individual difficulties and osu! collections | Implemented | [Storage and service](database.md#user-playlists), [HTTP](backend.md#database-backed-http-contracts), [Qt/client](frontend.md#user-playlists); stable source keys, unavailable entries, persisted custom covers and queue launch snapshots. Stable/lazer collections import with folders and refresh through the staged folder action. |
| Qt Songs, Playlists and Settings | Connected client | [Qt frontend](frontend.md#qt-frontend); shared session/controller, playback, library/media and staged folder selection/import/removal. Smoke probes are opt-in (`smoke-probes`). |
| Discord Rich Presence | Implemented; opt-in | Shared local-playback service, Qt persisted toggle/search, bounded IPC and reconnect; see [frontend](frontend.md#discord-rich-presence). Native Discord runtime acceptance remains separate. |
| System media controls | Implemented; automatic in live Qt | [MPRIS/SMTC contracts](frontend.md#system-media-controls) and [verification limits](development.md#system-media-controls-verification). Windows HWND/Qt lifecycle probes passed; Linux runtime, physical audio, panel and media-key acceptance remain unverified. |
| Local audio playback | Implemented in source | Explicit Play; deterministic engine/HTTP tests do not establish physical output or Windows behavior. |
| Hosted sources | Future direction | Provider, protocol and hosting remain undecided. |
| Database repositories and complete snapshot replacement | Implemented | [Database](database.md); SQLite default, PostgreSQL alternative, explicit reset for legacy databases. |

## Confirmed direction and deferred decisions

The product is a desktop music player for local osu! installations, eventually
also using hosted sources. Linux and Windows are current platforms. macOS is
unverified; Android and iOS are future goals. Platform-specific branches in
discovery do not establish that a complete app has been validated there.

Preserve source-neutral domain types, backend ownership of OS/source access,
a toolkit-free client, and a GUI concerned with presentation and events. Neither
the current Qt choice nor a server subprocess constrains the future platform
implementation. Hosted sources must not be ruled out by assuming every user
needs a local installation.

The shared services coordinate concrete repositories, installation-owned
snapshots and shared immutable metadata. Read [database](database.md),
[backend](backend.md) and the [API skill](../../.agents/skills/osu-radio-api/SKILL.md)
for those contracts. Hosting, providers, mobile implementation and output-device selection remain open. One shared server queue and automatic advance are implemented;
Qt's virtualized history/current/upcoming queue panel is implemented; shuffle and repeat (Off/All/One, persisted on the server, shown in Qt and MPRIS/SMTC) are implemented, with Linux native widgets and Windows still to be accepted manually.

## Evidence and maintenance

Follow [the maintenance policy](../../AGENTS.md#maintain-the-guidance): update
affected facts with behavior changes, preserving the distinction between current
source, placeholders, user-confirmed intent and open decisions. Check links and
commands against the checkout; keep actual task validation separate from
recommended checks. Read-only source inspection was the basis for this guide,
not a database migration, real import or playback test.
