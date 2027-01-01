# Action history

Choose **Functions → Action history** or **Actions → Action history**.
The list shows up to 200 groups, newest first. Each row gives the action,
its source, the latest local time and the elapsed time. On the same action
from the same source, the top row shows the repeat count and updates its
time. For example, two consecutive MIDI volume changes count as two even
when the requested levels differ. A later OSC command starts another row.

History is private to the operator window for this session. Only fixed
action IDs, a source category, a count and the latest timestamp are kept.
There is no argument, address, device name, credential, show title, path,
button name or script in a row. The list is never saved to a project or
profile. **Clear history** empties it immediately, including while locked.
Clearing leaves the current output and running sequences alone.

## What appears

- Steps of reviewed sequences from Actions, pinned Functions buttons,
  armed slides, output buttons or an approved local API controller.
  The originating controller request and each executed step appear
  separately. Waiting steps are omitted.
- Accepted local API actions, MIDI and OSC mappings, and LAN remote
  transport commands. Learning a binding, requesting status and rejected
  commands do not produce entries.
- Immediate slide instructions to clear layers or stop timers, and
  automatic slide advances on timer expiry or media end.

Rows confirm dispatch. An asynchronous device command or file operation
can still fail afterward. For faults, check its dedicated panel. Ordinary
operator navigation, editor changes and project undo have separate
workflows. History cannot replay actions or reveal their arguments.
