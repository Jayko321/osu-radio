# Approved architecture

This document records the user's approved architecture and why each boundary
exists. [Frontend](frontend.md), [backend](backend.md) and [database](database.md)
describe the implementation and contracts; [development](development.md) lists
checks and their limits. Approval is distinct from source confirmation or a
passing test.

## Decision authority

Architectural decisions belong to the user. Changing crate boundaries, state
ownership, dependencies, coordination, protocols, lifecycle or storage requires
the user's decision. Agents implement approved decisions and raise unexpected
architectural questions in the primary session before changing those decisions.
Routine implementation and fixes within these boundaries do not require a new
architecture approval. Neither an agent proposal nor today's implementation
creates a future product requirement.

## Approved state owners

| Owner in `osu-radio-client` | Responsibility | Reason and limit |
| --- | --- | --- |
| `TrackCache` | Canonical per-audio-source track store (`duration`, `volume_percent`, `mods`, `last_played_at_ms`, `TrackNamePreferences`) | Library, Playlists, Queue and Player store IDs plus row-specific context and project snapshots from `TrackCache` on demand, avoiding cascading mutations across lists. |
| `LibraryViewModel` | Songs IDs, search, sorting, loading and selected library track | Library results and selection survive playlist navigation independently. Selection alone never starts audio. |
| `PlaylistsViewModel` | Playlist list/detail, query, selected item, editor and item operations | A concrete playlist item has its own identity even when several difficulties share audio. Rows carry item ID and track together. |
| `SettingsViewModel` | Preferences, audio volume, audio mods (separate save lane) and registered folders | State/rules are reusable and work before a server connects; storage and native pickers are separate adapters. |
| `FolderSelectionViewModel` | Temporary staged discovery, preview counts and add/refresh/remove wizard state | Separated from long-lived `SettingsViewModel`; resets and cancels background scans/counts on close. |
| `PlayerViewModel` | Selected-track presentation, playback state, control availability and Play/Pause/Resume rules | Selected, current and loading tracks remain distinguishable. Entry IDs/tokens identify launches; waiting gates local audio and recovered pause preserves independent selection. |
| `QueueViewModel` | Full queue rows, history/current boundary, loading/operation errors and open-panel refresh | The client projects the queue from `TrackCache`; the server owns persisted queue order and assignments. |

The canonical `TrackCache`, domain view models and their support modules live in
`src/view_models/`; `src/controller/` holds direct modular `Controller`
orchestration (`library.rs`, `playback.rs`, `playlists.rs`, `queue.rs`,
`settings.rs`, `folders.rs`, `media.rs`, `system_media.rs`). Shared sorting and
title/artist preferences apply consistently across projections through `TrackCache`
and explicit controller inputs without duplicating list ownership.

One `AppController`, one event loop and the public `spawn/send/shutdown` facade
remain, preserving the toolkit-free boundary (Qt adapts `AppController` snapshots
and commands). The controller owns session lifecycle, background work,
orchestration and shutdown. It routes library and playlist updates separately.
Position updates do not resend collections. Async work retains request epochs,
revision/token checks, retry lanes, cancellation and acknowledged shutdown.

## Approved media and playback boundaries

The common client infrastructure owns media scheduling: visible, selected and
queue demand, four concurrent pipelines, priorities, generations, cancellation
and delivery acknowledgements. HTTP bytes are limited to 16 MiB per encoded cover
and the existing 30-second request timeout. Decode/cache installation or stale
result discard acknowledges delivery before a slot is released.

Qt owns image decoding, URLs and one bounded decoded cache shared across panels,
playlist artwork and editor drafts. The 64 MiB limit, proportional 1280px ceiling,
selected-cover protection and immutable version/epoch keys remain. The approved
client-memory work (2026-11-01) separates thumbnails (512px at DPR 1, 1024px at DPR 2,
1280px above that, chosen for attached screens) from the selected 1280px variant;
quality is part of the cache key. Only the selected cover installs the large variant. QML disables its additional provider cache. Keeping these facilities out
of toolkit-free VMs avoids making Qt resources part of reusable state.

Queue mutations join the existing `PendingPlayback` lane; additions are never
retried automatically. Queue viewport demand carries entry IDs, resolves through
the current Queue VM and shares audio/cache work with the other panels. The
Qt panel uses a separate TrackListModel for the complete queue, including history.
Entry IDs cross Qt as strings. The [T07 report](../impl/queue-rework/T07.md) records
client contracts and the [T08 report](../impl/queue-rework/T08.md) records model/panel
evidence; the [T09 report](../impl/queue-rework/T09.md) records insertion menus.
The [T10 report](../impl/queue-rework/T10.md) separates real-backend automated
probes from native platform and physical-audio acceptance.

The server owns persistence, source-file access, original audio serving and the
permanent queue. `crates/radio-protocol` owns the shared HTTP wire DTOs (`serde`
plus optional `openapi` feature enabled via server `docs`), independent of
database models. The client owns temporary audio downloads and the local playback
worker. `osu-radio-player` accepts local files and owns synchronous decoding,
seek, output, volume and tempo/pitch processing; it has no HTTP, database or GUI dependency.

The client session either owns a local child server (the default) or connects to an
existing server selected by `OSU_RADIO_SERVER_URL` in Qt. The latter session never
starts or stops a server process; server data and the queue remain shared. Both
modes use the same controller, HTTP API and local playback worker.

The server's availability worker is owned by `serve`, starts after state recovery
and listener preparation, and uses existing queue services for selection and guarded
result commits. `AppState` retains only a wakeup signal, not its lifecycle handle.
Its four blocking file operations run outside write transactions; checked entries
are not reopened on startup. Awaited shutdown stops selection/application, drains
started I/O and joins the supervisor. Drop requests the same stop without awaiting.
The existing child kill protocol remains; hard process termination cannot acknowledge
worker shutdown. See [backend lifecycle](backend.md#queue-availability-worker) and
[worker tests](../../apps/osu-radio-server/src/queue_check/tests.rs). This implements
the approved [T05](../impl/queue-rework/T05.md) without adding another queue owner.

## Approved client memory and tray behavior (2026-11-01)

The user authorized the full client-memory audit implementation, including visual
unloading in the tray. `Track` shares per-track metadata snapshots through `Arc`;
duration, volume, mods, IDs and listening dates stay independently mutable. Queue
entries, active playlist and editor PNG snapshots share allocations; actual edits
use copy-on-write without changing VM ownership or HTTP/DB contracts.

Hiding the window suppresses GUI media demand and list delivery, while audio,
server, tray and system integrations keep running. After 15 seconds, a QML Loader
destroys visual panels and Qt releases the decoded cache and scene resources.
Current renderer cleanup and measured glibc tuning are implementation details
documented in [frontend](frontend.md#qt-frontend).
Window/AppBridge and toolkit-free models survive. Returning restores current
snapshots, tab, queries, scroll and the editor draft; a quick return cancels the
unload. Minimization is not hiding. This is independent of the existing shutdown
and native media detach handshake. RSS/GPU release depends on Qt and the allocator;
Linux offscreen checks do not establish native Windows or physical audio behavior.

## Approved system media boundary

The approved [system media plan](../impl/system-media-controls.md) adds
`osu-radio-media-controls` with target-specific `mpris-server 0.10` (Tokio and
`unstable` for connection shutdown) and `windows 0.62`. It owns local MPRIS/SMTC
translation, latest-snapshot transport, ordered events, temporary encoded artwork
and acknowledged native cleanup. It has no client, HTTP, database or Qt dependency.
The existing client controller and view models retain all playback/volume/queue rules.

Snapshots describe the current assignment and matching worker, independently of
selection. Seek events carry `LaunchKey { entry_id, playback_token }`; the client
and worker reject stale launches. A relative seek beyond the known end enters the
existing transport lane as Next with its expected token checked again before HTTP
dispatch. SMTC cannot identify an action delivered by the OS after a track switch;
its protection starts at callback receipt. MPRIS volume changes internal volume;
the Windows system mixer remains independent.

Current-cover demand joins the existing four media pipelines, sharing HTTP bytes
with Qt while preserving Qt's decode acknowledgement. Only current encoded bytes
cross into the native crate; Qt decoding, cache and URLs remain GUI-owned. Live Qt
attaches automatically after window creation and awaits detach before destruction
on Close, event-loop exit and failed launch. A fatal
native error disables only this integration until restart, without retry; artwork
failure is nonfatal. See [source contracts](frontend.md#system-media-controls) and
[verification limits](development.md#system-media-controls-verification).

## Approved audio mods boundary

Plan decisions from the [adjustable speed and pitch plan](../impl/adjustable-pitch-speed.md),
recorded as implemented in [frontend](frontend.md#adjustable-speed-and-pitch):

- A separate `AudioModsService`/HTTP surface stores the mode switch, global profile
  and source-keyed individual profiles; volume contracts are unchanged. Individual
  absence is 1× and never inherits the global set. NC is DT with `adjust_pitch`,
  with no stored NC state.
- `SettingsViewModel` owns mods state and its save lane; there is no second
  event loop or new worker thread. One playback gate covers volume and mods.
- The player owns processing (Rodio speed for pitch-following, Signalsmith Stretch
  for preserved pitch) and reports **source** coordinates; DT/HT/NC names stay out
  of the engine. The client alone converts to UI time and back and sends the
  launch's own parameters with every assignment.
- Individual profiles travel in the DTOs, so Play needs no extra profile request.
  MPRIS/SMTC and Discord receive the applied speed; OS-side mod control is out of scope.

## Approved Qt presentation

`AppBridge` is an ordinary QObject for connection, lifecycle and update delivery.
It exposes readonly `library`, `playlists`, `settings`, `player` and `queue`
references. Those separate Qt VM adapters belong to the bridge, live for the
window lifetime and mutate properties/models only on the Qt thread. Queued
callbacks safely handle QObject destruction.

One `TrackListModel` implementation has distinct library, playlist and queue instances.
Playlist roles derive item identity from the row itself, never another list's
index. `Main.qml` composes separate Songs, Playlists, Settings and Player panels.
Existing playlist components and `QueuePanel` stay reusable. QML owns appearance,
geometry, keyboard focus, popups and local Settings filtering; playback command
selection belongs to the shared client.

The offline Qt gallery, client `mock` feature and Vizia code/resources/workspace
dependencies have been removed; fixtures needed by the server remain under the
server's ownership. Qt smoke probes (`OSU_RADIO_QT_SMOKE_TEST`,
`OSU_RADIO_QT_PROBE_CASE`, `tests/launch_smoke.rs`) are gated behind the opt-in
`smoke-probes` Cargo feature and are off by default in production builds.

## Temporary settings storage

**QSettings is temporary storage.** Qt continues reading/writing the existing
native keys with current defaults, immediate session display and error handling:
`display/use_unicode_titles`, `display/use_unicode_artists` and
`integrations/discord_rich_presence`. The organization/application remain
`osu-radio/osu-radio-qt`, UserScope/NativeFormat, without fallbacks. A failed write
retains the session choice; load failures report errors and preserve established
default behavior. Preferences are available without a running server.

The common Settings VM owns values and settings rules. Qt owns native reads,
writes, paths/format and the translation of storage failures. Audio preferences
retain their existing backend storage/retry workflow. This split avoids treating
a temporary toolkit store as the long-term settings architecture.

## Implementation evidence

| Implementation | Source |
| --- | --- |
| Shared HTTP wire DTOs | [radio-protocol](../../crates/radio-protocol/src/lib.rs) |
| Public command facade and single event loop | [controller.rs](../../crates/osu-radio-client/src/controller.rs) |
| Direct modular controller orchestration | [library](../../crates/osu-radio-client/src/controller/library.rs), [playback](../../crates/osu-radio-client/src/controller/playback.rs), [playlists](../../crates/osu-radio-client/src/controller/playlists.rs), [queue](../../crates/osu-radio-client/src/controller/queue.rs), [settings](../../crates/osu-radio-client/src/controller/settings.rs), [folders](../../crates/osu-radio-client/src/controller/folders.rs), [media](../../crates/osu-radio-client/src/controller/media.rs), [system_media](../../crates/osu-radio-client/src/controller/system_media.rs) |
| Canonical track cache by audio source ID | [track_cache.rs](../../crates/osu-radio-client/src/view_models/track_cache.rs) |
| Library view model | [library.rs](../../crates/osu-radio-client/src/view_models/library.rs) |
| Playlist view model and atomic item/track rows | [playlists.rs](../../crates/osu-radio-client/src/view_models/playlists.rs) |
| Settings view model and audio/mods support | [settings.rs](../../crates/osu-radio-client/src/view_models/settings.rs), [volume.rs](../../crates/osu-radio-client/src/view_models/volume.rs), [mods.rs](../../crates/osu-radio-client/src/view_models/mods.rs) |
| Folder-selection wizard view model | [folders.rs](../../crates/osu-radio-client/src/view_models/folders.rs) |
| Player view model and primary command rules | [player.rs](../../crates/osu-radio-client/src/view_models/player.rs) |
| Full queue projection and operation view model | [queue.rs](../../crates/osu-radio-client/src/view_models/queue.rs) |
| QObject delivery/lifetime | [app_bridge.rs](../../apps/osu-radio-qt/src/app_bridge.rs) |
| Domain Qt adapters and reusable track model | [qt_view_models.rs](../../apps/osu-radio-qt/src/qt_view_models.rs) |
| Window composition | [Main.qml](../../apps/osu-radio-qt/qml/Main.qml) |
| Independent visual panels | [Songs](../../apps/osu-radio-qt/qml/SongsPanel.qml), [Playlists](../../apps/osu-radio-qt/qml/PlaylistsPanel.qml), [Settings](../../apps/osu-radio-qt/qml/SettingsPanel.qml), [Player](../../apps/osu-radio-qt/qml/PlayerPanel.qml) |

The source map is maintained in [frontend](frontend.md). Source access and queue
contracts are in [backend](backend.md#database-backed-http-contracts).
Executed verification and limits are recorded in the
[development guide](development.md#view-model-refactor-verification). Source
ownership and passing offscreen probes do not prove physical sound or native
Windows interaction.

## Deferred decisions

Future settings storage and migration, hosted-source providers/hosting, mobile
implementation and output-device selection remain undecided.
Qt and the supervised child server are current implementation choices, not
requirements for every future platform. Linux and Windows are current targets;
macOS is unverified, Android/iOS are future goals. No dependency upgrade or new
provider is selected by this refactor.
