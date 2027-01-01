# Slide animation and transition commands

Use the authenticated [local API](../api/README.md). These commands change session settings and never modify the saved show. They are unavailable while output is locked or the Edit page is active.

```json
{"action":"change_slide_timeline_speed","value":0.5}
```

The numeric multiplier ranges from −10 to 10. Zero holds the current position. Omitting the value resets the speed to 1.

```json
{"action":"change_transition","id":"text","type":"slide","duration":600,"easing":"cubic","custom":{"direction":"bottom_top"}}
```

```json
{"action":"change_transition","id":"media","type":"crossfade","duration":800}
```

- The transition applies to subsequent takes. A transition stored on a layout occurrence (including an explicit cut) takes priority. Item-specific transitions continue to apply. Changing a default does not restart a transition already in progress.
- Use `text` or `media` as the ID. The defaults are `text`, `fade`, 500 milliseconds and `sine`. Each request replaces the default for its ID. A duration of zero cuts immediately.
- Supported kinds are `none`, `fade`, `crossfade`, `slide`, `scale`, `fly`, `blur`, and `spin`. Spin rotates supported vector text. Bitmap glyphs, images and background media use the opacity component. Blur uses weighted samples. Background transitions apply to still backgrounds. Live camera and video frames remain under their media controls.
- Easing accepts `linear`, `sine`, `cubic`, `circ`, `back`, `elastic` and `bounce`. Optional `custom.direction` accepts `left_right`, `right_left`, `bottom_top` or `top_bottom`. Both `duration` and `delay` accept 0 to 60,000 milliseconds. `fadeInOffset` accepts 0 to 100 percent.
