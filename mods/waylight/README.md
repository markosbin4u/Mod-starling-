# Waylight

`v0.6.0` · Client-only · Starling v0.9.2 / Java 26.3

Keep a small waypoint diamond in sight through terrain when far away. Within 72 blocks it becomes a soft, color-coded beam and a ground ring. Nearby beams are brighter and depth-tested; an occluded beam switches to a brighter, through-wall icon. **Nearby beams** in Mod Settings switches all points to icons. At most three current-dimension markers render, with an explicitly tracked marker taking priority, and distant markers stop beyond 8,192 blocks. No forced camera movement or through-wall block highlighting.

- `/waypoint` opens a touch dashboard. Bind **Open waypoints** in Starling Touch Controls for a one-tap shortcut; the default keyboard shortcut is **K** and you can change it in Controls.
- Search by name, drag the list or use the arrows, and cycle **Filter** between all dimensions, this dimension, and favorites. **Sort** cycles newest, nearest, and name. Selected rows show coordinates on wider screens.
- Press **New** or **Edit** to open the waypoint designer. Enter a name, tap a color and icon directly, preview the world label, and tap the star to save the waypoint as a favorite. Point the crosshair at a world icon to show the name; the icon remains visible when the nearby beam is on.
- Mod Settings has **Smaller world icons** (on by default), **Distance on aim**, and **Tracked waypoint only**.
- **Last death marker** saves and tracks your latest death location on respawn, as a red X. Disable it in Mod Settings if you do not want it.
- `/waypoint add "My base"` creates a named point. `/waypoint rename "New name"` renames the tracked point.
- Waypoints save locally in `config/waylight/`. **Profiles are manual, not automatically bound to a world/server.** The default profile is shared across worlds, but markers are filtered by dimension. For worlds you want to keep separate, run `/waypoint profile my_world` after joining; choose the same profile again after restarting Starling. Profile IDs allow ASCII letters, numbers, dashes and underscores. No data is sent to servers. Waylight 0.6 reads older saves, but saves edited after updating use the new favorites-aware format. Back up your config before downgrading.

Import `waylight.smod`, go to **Options → Mods → Compile**, and restart. Phone appearance and touch should be checked in-game; host tests do not exercise the renderer.
