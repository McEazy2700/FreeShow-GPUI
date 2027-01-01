# Animating individual layers

1. Open **Edit**, select an item on the canvas or in Layers, then expand **Item animation**. Selecting several layers applies the edit to those layers together. In a mixed selection the controls show the first layer's values. Choosing an effect sets its type on each layer. A duration step adds or subtracts that amount from each layer's own duration.
2. Set **Base** for the item's default transition. Choose **In** for an entrance from clear, **Out** for an exit to clear, or **Between** for switching slides. A specific phase overrides Base. **Reset phase** removes just that override. **Inherit all** removes the whole item transition, leaving scrolling, waits, display duration and other actions intact. On a slide switch a missing Between uses Base, then the corresponding In or Out override if Base is absent.
3. Choose the effect, then adjust duration in milliseconds and cycle easing. For Slide or Fly the arrow indicates the direction of travel for the selected phase. The Out arrow accounts for FreeShow playing that motion backwards. Lag delays the incoming transition by a percentage of its duration.
4. Set **Display duration** to hide a layer automatically. **Reset** leaves it up until cleared. For a text box use the separate In and Out delay fields above the panel. A selection of other layers has delay controls in the animation panel. Scroll controls appear for a single text box.
5. **Preview animation** replays the selected phase on the selected layers, including pending edits to their positions. **Stop** closes the preview. **Apply** saves the changes together. Undo restores the previous slide state. Repeated occurrences refer to the same source items, so editing them changes each repetition.

## Timing and output

The native renderer uses one monotonic clock per take. The display timer starts on the take or when a click or line reveal first makes the item available. It runs concurrently with the entrance wait and transition. A duration shorter than the entrance wait can therefore hide the item before it appears. At expiry the item disappears immediately. The Out delay applies when leaving the slide and does not extend this timer. The regular operator tick checks for expiry, so visibility can lag the deadline by one tick, ordinarily up to 120 ms. A dynamic text refresh preserves deadlines. A new take or stepping back past a reveal and revealing again restarts the timer.

The slide source, thumbnails and other occurrences stay intact. Expiry affects the current program snapshot and the stage text derived from it. Expiry only changes visibility. Stop a camera or decoder separately when capture or playback must end.

The editor preview supports up to 24 layers, caps waits at five seconds and caps display duration at ten seconds. The show retains the full timing. Base previews its own entrance and Between previews the incoming side of the transition. The preview opens no camera or video decoder. Camera and video items use their inactive previews.

## File compatibility

FreeShow stores transitions under each item's `actions.transition`, with optional `in`, `out` and `between` members. Duration is in milliseconds. `actions.showTimer`, `actions.hideTimer` and `actions.displayDuration` use seconds. Supported waits and display durations are bounded to one day. The item transition duration limit is 60 seconds. Ordinary edits preserve unrelated actions and unknown object keys. Editing a protected group fails together.

Spin uses native glyph outlines and panel geometry and composes with static text and shape rotation. Images, live inputs, videos, widgets and scrolling items use the opacity portion of Spin. Unsupported glyph outlines and very long text can also fall back to a fade. Blur uses a nine-sample approximation. These are item transitions, separate from slide timeline keyframes and overlay durations.
