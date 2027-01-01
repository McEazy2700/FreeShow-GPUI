# Stage designer

Use **Stage** to prepare a confidence monitor for presenters. Choose the stage monitor in output settings, then use **Open stage window**. The audience and stage can be on different displays.

Choose **Confidence** or **Side by side** to create a layout. Select a box on the canvas or in **Layers**, then drag it to move it. Drag the lower-right handle to resize. **Snap 20 px** uses the design grid. **Back** and **Forward** move the selected layer through the stacking order. Use **Hide** to keep the box in the layout without drawing it. **Undo** and **Redo** work on the draft.

Editing a draft leaves the live stage window on its previous layout. **Save & use** updates the stage without taking another slide. **Cancel** discards the draft. Export a draft or a saved layout as a FreeShow `.fsstage` file.

## Independent stage windows

In **Settings**, choose **+ Stage output**. Pick a monitor and choose windowed or full screen. Each stage, including the primary one, has its own layout choice.

| Choice | What appears on that window |
| --- | --- |
| Follow | The active Stage design, including changes made with **Save & use** |
| Default | The built-in confidence monitor |
| Saved layout | The chosen design, even when the operator switches to another layout |

The primary stage follows the designer by default. While viewing another operator’s paired stage, the remote content takes precedence and the local assignment is held until you stop viewing. A pinned window picks up edits to its own layout. Renaming a layout keeps the assignment. To delete a pinned layout, first switch those windows to a different layout or remove their output profiles. The field `{stage_output_layout}` in a stage text box uses that window's layout name.

**Open stages** and **Close stages** affect only stage windows. **Open audiences** and **Close audiences** leave them alone. There can be up to 16 output profiles total, including the primary audience and primary stage. Additional stages do not participate in audience scene assignments, layer masks or audience style copying.

By default, stages open on the operator display. Automatic audience routing reserves external monitors explicitly assigned to a stage. If a monitor disconnects, the app waits for its identity to reappear. **Cancel reconnect** stops waiting. If a saved layout goes missing, choose a replacement in Settings before reopening its window.

## Slide previews

- **Slide offset** counts enabled slides relative to the live cue. Use −1 for the previous slide, 0 for the current slide or +2 for the slide after next. There is no wrap at either end of a show.
- **Text box** selects one text item. Use **All** to combine multiple boxes. **Invert boxes** reverses their order. Items bound only to other outputs stay hidden.
- **Lines** limits the beginning of an upcoming slide or the end of a previous slide. Use **All** for the full slide.
- **Keep style** uses the original item positions and text formatting. **Include media** adds the slide background. The current slide can use a playing video or camera. Other offsets use available still images. Chord rendering takes priority over original formatting when enabled.
- **Fit text** shrinks the font if necessary. **Fixed size** keeps the selected font size and clips overflow. Use **Box color** for contrast and **Labels** for stage-only captions.
- **Progress** cycles through numbers, a bar, groups and project items. Group mode supports initials and child progress. Project mode can show names or metadata. Long lists follow the current item.
- **Clock** cycles through seconds, hours and minutes, analog and date views. Imported custom formats use the native clock renderer. **Timer** can follow the current timer automatically or bind to a named timer.
- Text boxes accept [dynamic fields](../dynamic/README.md). Use **Copy field** in [Variables](../variables/README.md) to place a live project value into a label.

## File compatibility

The editor uses a 1920 × 1080 workspace. Imported pixel coordinates scale to the workspace and percentage coordinates remain relative to the canvas. A layout contains up to 64 items. There can be up to 128 layouts. Display-only import supports slide text and notes, clocks, timers, trackers, current output, variable links and text fields. Unsupported item types cause an import error. Imported actions, scripts, passwords, flash triggers and access controls are not part of the exported layout. Keep original files for use with other FreeShow features.

## Stage chat

Add **Stage chat** to a saved stage layout. On the Stage page type a short, single-line message and choose **Send to stage**. Up to three messages are held in memory. **Clear chat** removes them and the draft. Changing or saving the layout clears the posted messages. Lock blocks sending. Clear all stops the feed.

Stage windows following this layout or pinned to the same saved layout share the messages. Other layouts and the audience do not receive them. The stage preview also displays them. Only the box and style are exported to `.fsstage`. Messages do not enter the public slide data, operator API chat or remote navigation.

### Link two native stage operators

Use two instances of FreeShow GPUI on the same trusted private IPv4 network. Both computers need a saved, active layout containing a visible **Stage chat** box. The layouts can differ. This works with a second native operator. It does not serve the browser-based StageShow protocol.

1. On the host, open **Stage → Stage link…** and choose **Host on LAN**. The host listens on one private address and a temporary port. Enter a specific local IPv4 address first if you have several interfaces. Use `127.0.0.1` only for two instances on the same computer.
2. Choose **Copy invitation** and pass it privately to the other operator. The invitation contains the session secret. Anyone holding it can join and post immediately to the stage. Clear the clipboard after transfer. The invitation expires in five minutes and the listener closes after one successful pairing.
3. On the second computer choose **Stage → Stage link…**, paste the invitation into the masked field and choose **Check invitation**. Verify the displayed destination with the host, then choose **Connect**. The shared secret authenticates the connection. Verify the person separately.
4. Use the separate **Send to peer** field for new messages. Both stage layouts show the message with a **You** or **Peer** prefix. **Send to stage** stays local. The chat channel never sends earlier posts, private drafts, presentations or media. Messages can contain up to 240 characters on one line. The other operator sees them immediately, without a moderation step.
5. The connection stays active when you leave Stage. Use the status badge to return and read new messages or **Stop** to disconnect. **Clear chat** clears only your computer’s chat and drafts. Stopping removes paired messages from both boards. Lock, Clear all, editing or switching layouts, and loss of connection also end the session. There is no automatic reconnect.

The stage link uses an encrypted Noise NNpsk2 connection over TCP. It accepts bounded chat messages, stage-view offers, approved text layouts and keepalives. It cannot run commands, send callbacks or change slides. A session lasts up to 12 hours. A dropped link can lose in-flight messages. Confirm important cues with a reply. No conversation or invitation is saved by FreeShow GPUI.


### Follow a stage with another native operator

Pair the two computers as described above. Pairing alone shares chat. Only the invitation host can offer a stage view. The guest cannot browse projects, request other layouts or control the show.

1. On the host, use a saved layout with a visible **Stage chat** box and at least one visible text, clock, timer or progress box. Verify the person on the linked computer. Check all the fields in this layout, including upcoming slides and speaker notes.
2. Choose **Share layout…** and review the warning. **Offer with notes** authorizes this guest to receive stage text, including any displayed presenter notes and future cue changes. The guest receives only an offer at this point.
3. On the guest computer, choose **View stage** to replace the Stage preview and primary stage window. **Decline** keeps chat active without viewing the host's content. Audience windows and additional stages stay local. The app never opens another output automatically.
4. Advance on the host as usual. The guest follows live cue changes while the host continues working in Show. Each operator's **Stage chat** boxes use their own board. Messages sent with **Send to stage** stay on the sender's computer.
5. Choose **Stop viewing** or **Stop sharing** to return to the local layout and keep chat connected. A new offer requires fresh approval. Use the red **Stop** in the top bar to end the entire link. Lock, Clear all, a layout change or replacing the first project show also ends the shared view. A stalled view disconnects after seven seconds without a refresh.

The host sends the layout background and visible text boxes with position, font size, alignment, bold weight and colors. It resolves live fields, timers, speaker notes and slide offsets locally. The guest draws literal text in GPUI. Clocks show the host’s digital time and progress shows slide numbers. Text resembling a file path or URL is suppressed. Never include secrets in visible fields, even in boxes that clip long text on your monitor.

For text thumbnails, enable **Keep style** on the host’s current and next slide boxes and leave chords off. Use **Box color** for contrast. The guest draws each thumbnail from the same approved slide text with the original text box geometry, base font size, alignment, colors, bold and italic styles. Both computers need a build with this feature. Guests use their local system font. Line wrapping may differ. The view omits media, project identifiers, font names, custom headers, output previews, embedded widgets, metronomes and chord positioning.

A formatted preview stays blank if the approved text cannot be reproduced exactly, exceeds the text budget or contains unsupported elements such as a timed reveal, scrolling text or an off-canvas text box. Up to 32 original text blocks can appear across thumbnails. Inline color, weight and italic changes use up to 96 text runs per view. Additional runs use the text block's base style. Leave **Keep style** off for a plain text confidence monitor.

A view contains up to 64 boxes, 3,000 UTF-8 bytes per box and 12,000 bytes total. Longer plain text is shortened at a character boundary. Boxes over 64 KiB are omitted. The host samples up to four times per second and refreshes unchanged layouts every two seconds. The encrypted frame limit is 48 KiB. Receiving a view does not save a layout, interpret dynamic references or load media. Both operators need a build supporting native stage following.

![Host offer and guest approval above two successive guest stage views](../../docs/stage-follow.jpg)

The `src/stage/follow.py` test opens two native operators on loopback within an isolated Xvfb desktop. It verifies chat-only startup, both approval steps, pixel equality of current and upcoming thumbnails on the host and guest, speaker notes, hidden content and path suppression, unchanged guest audience pixels and restoration of the guest's local layout. The companion `src/stage/paired.py` tests private and paired chat separately.

### Switch the guest's layout from a controller

The invitation host can let an authenticated [local API](../api/README.md) controller change the stage view for the current guest. The host's designer, local outputs, project and live slide stay in place. Use `change_stage_output_layout` to route a local stage window.

1. Start the local API on the host and share a stage as above. Wait for the guest to accept.
2. In **Stage → API peer layouts…**, choose **Review •** beside a saved layout. Only layouts with visible, shareable text, clocks, timers or progress are eligible. Check the guest preview for private content. **Allow with notes** permits all authenticated controllers in this session to share these fields, including notes on future cues. Repeat for each layout the controller may select.
3. Call `get_stage_layouts`. Use the exact saved `id` of a row with `canSwitchPeer` set to true. The `peerActive` flag identifies the host's current choice. Replace the example ID in this WebSocket message or authenticated REST POST body.

```json
{"action":"id_select_stage_layout","id":"01b574ddfe2545fab1eddbdb920a33fe"}
```

The next shared frame uses that layout. **Return to original** restores the initial view and keeps the approvals. **Revoke •** withdraws a layout's approval. Revoking the selected layout, choosing **Revoke all** or stopping the API restores the original view. **Stop sharing** ends the guest view. Approvals expire when the share or API session ends. Requests queued before approval are rejected.
