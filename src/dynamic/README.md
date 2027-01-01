# Dynamic text

Type a field inside braces in a text box, overlay message or custom stage label. The editor keeps the original text and formatting. The slide preview and live output resolve the fields. Taking a slide freezes its source content and project order. Clocks, scheduled sections, named timers and media time continue to update about once a second.

## Field syntax

- Use lowercase and replace spaces in names with underscores. A timer named **Walk In** becomes `{timer_walk_in}`.
- Add a signed offset for a relative position. `{show_name+2}` selects the show two non-section rows ahead. Imported media or other retained rows occupy a place and return an empty title. `{slide_notes-1}` reads the previous enabled slide.
- Add an index to select one part. `{slide_text+1#2}` selects text box 2 on the next enabled slide. `#0` is the combined or active value.
- Add a fallback such as `{meta_author|Unknown}` or `{scripture_reference_last?}`. Missing list entries without a fallback keep the original token. Unknown fields stay literal.
- An exact name wins over a numeric suffix. For example, a timer named **Break-2** works with `{timer_mp_break-2}:{timer_sp_break-2}`. For a **Room#4** column, `{$team__room#4#2}` selects that column in row two.

| Source | Fields and behavior |
| --- | --- |
| Project | `active_project_name`, `project_item_number`, `project_items_count`, `project_section`, `project_section_notes`, `project_section_time`, `project_section_time_until_next`. Item counts include section headings and retained entries. |
| Show | `show_name`, `show_text_full`, `layout_slides`, `layout_notes`, `meta_title`, `meta_ccli` and other metadata names prefixed by `meta_`. |
| Slide | `slide_number`, `slide_text`, `slide_notes`, `slide_group`, `slide_group_color`, `slide_group_text`, `slide_group_upcoming`, `slide_group_upcoming_color`. Group text includes child slides. Legacy next and previous aliases remain available. |
| Scripture | `scripture_text`, `scripture_book`, `scripture_book_abbr`, `scripture_chapter`, `scripture_verses`, `scripture_name`, `scripture_number`, `scripture_reference`, `scripture_reference_full`, `scripture_reference_last`. Use `scripture2_text` for a second translation. FreeShow's per-slide custom values take priority, including numbered verse pairs. Native passages supply the verse text, edition and reference from the selected passage. |
| Clock | `time_date`, `time_month`, `time_year`, `time_hours`, `time_minutes`, `time_seconds`, `time_str_month`, `time_str_day`. Day and month names follow the app language. Offsets use the named unit and local calendar. Month offsets carry excess days forward, so January 31 plus one month falls in March. |
| Named timer | `timer_walk_in` displays the full clock. `timer_m_walk_in` gives total minutes and `timer_s_walk_in` gives the seconds part. Use `mp` and `sp` for two digits. `timer_seconds_walk_in` gives signed total seconds. Full timers over 24 hours prefix the day count, as in `1, 01:00:03`. The live planner takes priority over a saved project timer. |
| Project variables | `{$host}` and `{variable_host}` refer to the same value. Text may contain other fields. `{$team__name}` selects the active row and `{$team__name#2}` selects row two. Saved random draws support zero padding, `{variable_set_ticket}` and `{$ticket_history}`. |
| Audio and video | `audio_time`, `audio_countdown`, `audio_duration`, `video_time`, `video_countdown`, `video_duration`, `audio_title`, `audio_volume`. Direct playback takes priority over playlist decks. Artist, album, subtitle, genre and year need saved audio metadata. |
| [Text and RSS feeds](../feeds/README.md) | `{txt_venue_notices}` and `{rss_news#2}` resolve operator-approved session sources. A live field takes priority over saved data. |
| Outputs | `active_layers`, `active_styles` (active template names), `output_windows_active`, `outputs_locked`, `stage_output_layout`, `log_song_usage`. |
| Connected OBS | `stream_status`, `stream_duration`, `stream_recording_duration`, `stream_fps`, `stream_bitrate`. Bitrate is the average in kilobits per second computed from OBS bytes and elapsed time. |

## Scheduled sections on stage

Use `{project_section}` to display the current section, `{project_section+1}` for the next heading, and `{project_section_time_until_next}` for the time until it starts. For example, if the service has **Doors** at 09:45 and **Welcome** at 10:00, a label reading `{project_section} · Next {project_section+1|—} · {project_section_time_until_next}` displays **Doors · Next Welcome · 02:00** at 09:58. At 10:00 the current title changes to **Welcome** even if the slide stays on screen.

A project with saved section start times uses the most recent local start time today. Use 24-hour `HH:MM` or `HH:MM:SS` values. Before the first start, the first heading is used. Ties use the first matching heading in project order. Relative offsets walk the original heading order, including headings after the final show. Without valid times, the current heading is the one above the presented show, or the first heading if the show comes before it.

Stage labels and overlays use the project captured at presentation, even if the live slide has no fields. Browsing another project privately leaves those titles and notes unchanged. Clear the program to blank the project and slide fields, or take another slide to refresh the saved order.

## Saved data and limits

An imported project can supply saved interaction, RSS, plain-text and stream values in a `dynamicValues` map on the slide, show or project manifest. Arrays support indexed lookups. Image fields such as `exif_device` and `exif_iso` read the referenced background's embedded EXIF metadata. The resolver does not fetch feeds, open files, read image tags from disk or start an interaction service. Use a fallback for unavailable data.

Variables may nest up to eight levels. A cue has a budget of 256 field evaluations and 64 KiB of replacement text. These limits keep circular references and oversized imports bounded. A closed or cleared program leaves slide-specific fields blank on newly shown overlays.

Run `cargo test dynamic::` for parser and substitution tests. The desktop operator scenario also exercises live planner values and overlays.
