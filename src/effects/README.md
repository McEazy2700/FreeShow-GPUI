# Creating effects

Open **Effects** in the bottom drawer. Drag the top edge of the drawer upward for a larger workspace. Selecting an effect previews it on the left. **Take live** starts a fresh copy on the audience outputs. **Stop effect** clears it. Both controls honor the output lock.

## Design and save

1. Choose **New** for a star field, **Copy** for a variation of any preset, or **Edit** for a saved custom effect. Built-in layers are protected.
2. In **Canvas**, set a name, background, opacity from 0 to 1, speed from 0.1 to 4, and duration in whole seconds. Zero runs continuously. Toggle **Under slide** or **Over slide** to place the effect.
3. Choose **+ Layer** to add a procedural layer. In **Layers**, select a layer to edit its properties. The list starts with the frontmost layer. Use **Raise**, **Lower**, **Duplicate**, **Hide**, **Show** and **Remove** to compose the scene.
4. Choose **Preview** after typing a value. Changing tabs or selecting a different layer also applies the fields. **Undo** and **Redo** in the effect toolbar step through up to 24 changes within this draft. **Cancel** discards it.
5. Choose **Save new effect** or **Save changes**. Neither saving nor deleting a preset changes a live effect. Choose **Take live** again to publish a revision. Click **Delete** and then **Confirm delete** to remove a custom preset.

Try a transparent wave over text. Make a new effect, leave the background empty, choose **Layers** and hide the stars. Add **wave**, set its color to `#5dc5fa99`, amplitude to `28`, wavelength to `740`, and speed to `1.5`. Use the side control to attach the wave to an edge. Choose **Preview** before saving.

## Values

Canvas backgrounds accept a hex color, an empty field for transparency or two opaque stops such as `linear-gradient(#003366, #001d3d)`. Single layer colors accept hex, RGB and RGBA. Enter palettes as space-separated hex values. Coordinates X and Y and wave offsets are fractions from 0 to 1. Sizes are pixels on the 1920 × 1080 design canvas. Negative speeds reverse supported motion.

| Family | Supported layers |
| --- | --- |
| Particles | stars, galaxy, rain, snow, fireworks, confetti, bubbles |
| Scenery | wave, grass, mountains, city, candle, sun, rainbow, fog |
| Light and color | spotlight, lens flare, aurora, bloom, mesh gradient, rays, cycle |
| Geometry | circle, rectangle, triangle |

The built-in and custom effects use native GPUI painting with a shared clock. Glow, haze, gradients and particle motion are visual approximations. Imported mesh gradients respect pixel crop insets. Cycle layers use FreeShow’s 24-second day with color and alpha stops. Changing the cycle palette places stops at equal intervals. Asset layers, lightning, custom CSS, output bindings and crop masks on other layer types are unsupported. Imported documents cannot request a script, external service or media asset. Review any imported data before using it live.

## Local library and exchange

Each profile stores custom effects as a FreeShow dictionary in `custom-effects.json`. Existing preset adjustments stay in `effects.json`. **Import** opens a local JSON effect, a FreeShow effect dictionary or the `effects` dictionary within a settings file. With multiple entries, choose one compatible effect to preview privately. Unsupported entries are counted and skipped. Saving the imported effect assigns a fresh local ID. **Export** writes the selected preview as a one-entry dictionary. The displayed ID of a saved effect can be used with the local `id_start_effect` API. The optional `gpuiSpeed` field sets overall playback speed in this native app.

An example single effect is shown below.

```json
{
  "name": "Quiet night",
  "background": "#071729",
  "placeUnderSlide": true,
  "displayDuration": 0,
  "opacity": 0.8,
  "items": [
    {"type": "stars", "count": 230, "size": 2, "speed": 1},
    {"type": "wave", "offset": 0.12, "amplitude": 28, "wavelength": 740, "speed": 1.5, "color": "#5dc5fa99"}
  ]
}
```

Limits include 128 saved effects, 24 layers per effect, 1,500 particles per layer, 64 colors per palette, 64 KiB per effect and 2 MiB per library or input file. A separate rendering budget limits expensive combinations. If the library changes externally, restart to reload it before saving. Invalid libraries are left intact for recovery.
