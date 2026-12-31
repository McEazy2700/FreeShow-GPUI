# Scenes

Open **Functions → Scenes**. Scenes are saved in the local application data folder and stay available when you change projects.

1. Choose **New** or select a saved scene to cue it in preview.
2. Choose **Scene only** for a clean canvas, **Include program** to keep the current presentation underneath, or **Copy Audience style** to include the presentation with a snapshot of a display's style.
3. Add overlays from the project. Their content is copied so the scene can be recalled after changing projects. Use the arrows to reorder layers, and **Hide** to leave an overlay in the preset without displaying it. Overlays marked as underlays still draw below slides.
4. Choose the audience outputs. **All** targets every configured audience display. The preview shows the first target, including its display masks. The stage follows the underlying presentation.
5. **Save** stores the preset without changing the audience picture. **Take** switches the selected displays, including any that open later. The operator monitor shows the primary audience composition while a scene is active there. Live scenes stay unchanged as you edit until you take another snapshot.
6. Use **Clear** beside an output to restore its program, **Clear scenes** to restore every program, or **Clear all** to clear the entire presentation. Output lock protects scene takes and clears. Scenes start inactive each time you launch the app.

## Media and imports

**On-air input** uses the current live camera or monitor capture. Start capture in Camera, inspect the private preview and take it live there first. That step sends the source to any displays already showing live program media. Scene selection never starts capture. An imported media input must be mapped to **On-air input** or removed. Network sources, hardware-specific identifiers and scene actions cannot be activated from a scene file.

**Import** accepts an exported scenes JSON or FreeShow's `Config/settings_synced.json` with its neighboring `overlays.json`. Referenced overlays and styles are copied, leaving the source files unchanged. Missing overlays, unknown styles and unrecognized output bindings must be resolved before taking the scene. Remap outputs using **All**, then select any specific displays you need.

**Export** writes a JSON library of the saved scenes and their referenced definitions. External media files are not packed. The importer understands basic style layer masks, solid background colors, fit and aspect ratio. Upstream effects, linked templates, audio controls and automated actions are retained as data only. Review imported scenes in preview and rehearse them before an event.

Libraries are limited to 16 MiB, 512 scenes, 1,024 distinct overlay definitions and 64 overlay slots per scene. A failed import or save leaves the previous library intact.
