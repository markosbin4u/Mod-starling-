# Waylight

`v0.2.0` · Client-only · Starling v0.9.2 / Java 26.3

Keep a small waypoint diamond in sight through terrain when far away. Within 72 blocks it becomes a soft, color-coded beam and a ground ring. Nearby beams are brighter and depth-tested; an occluded beam switches to a brighter, through-wall icon. **Nearby beams** in Mod Settings switches all points to icons. At most three current-dimension markers render, with an explicitly tracked marker taking priority, and distant markers stop beyond 8,192 blocks. No forced camera movement or through-wall block highlighting.

- `/waypoint` opens a touch dashboard. Bind **Open waypoints** in Starling Touch Controls for a one-tap shortcut; the default keyboard shortcut is **K** and you can change it in Controls.
- Type a name in the native text field, then press **Add here** or select a row and press **Rename**. Native buttons handle track, show/hide, symbol (home, flag, gem, chest, skull), color, confirmed deletion, pages and mute. Escape/Back exits.
- **Last death marker** saves and tracks your latest death location on respawn. Disable it in Mod Settings if you do not want it.
- `/waypoint add "My base"` creates a named point. `/waypoint rename "New name"` renames the tracked point.
- Waypoints save locally in `config/waylight/`. **Profiles are manual, not automatically bound to a world/server.** The default profile is shared across worlds, but markers are filtered by dimension. For worlds you want to keep separate, run `/waypoint profile my_world` after joining; choose the same profile again after restarting Starling. Profile IDs allow ASCII letters, numbers, dashes and underscores. No data is sent to servers.

Import `waylight.smod`, go to **Options → Mods → Compile**, and restart. Phone appearance and touch should be checked in-game; host tests do not exercise the renderer.
