# Waylight

`v0.8.2` · Client-only · **Starling v0.9.2 or v0.9.3 / Java 26.3**

Waylight keeps personal waypoints visible through terrain, with a soft depth-tested beam nearby when clear. Markers share the same tint and 12 pixel icons in the world, list, and designer: pin, home, flag, gem, loot, skull, cross, mine, portal, bed, sword, and tree. Your latest death is a red cross. A tracked point shows its name and distance by default, and a small arrow points toward it when it leaves the screen. Other names appear when aimed at.

- Open with **K**, `/waypoint`, or **Open waypoints** in Starling Touch Controls. Search by name; filter all dimensions, local, or favorites; sort by recent, distance, or name. Drag the list or use the pager. Tap a row to select it, tap it again to track or untrack, or tap its star to toggle favorite. Deletion requires a second press within three seconds.
- **Lantern Trail:** an illustrated dusk header, lantern wells, dimension scenery, bearing arrows, and an animated campsite for empty profiles. List scenery can be turned off independently. Reduce effects keeps illustrations static and disables the decorative pulses and motion.
- **New / Edit** opens the designer. Enter a nonblank name, select a color and icon, and check the preview and coordinates. `/waypoint add "My base"` still supports automatic styling; `/waypoint rename "New name"` renames the tracked point.
- **Options → Mods → Waylight:** nearby beams, last-death marker, marker size, marker limit (3/5/8; default 5), always show tracked name, distance on aim, tracked-only, and Reduce effects. Previous sizing reads the original compact preference. Reduce effects removes pulse, fades, scroll easing and the halo. At most three beams are drawn, regardless of the marker limit.
- **Local saves:** `config/waylight/<profile>.txt`; WAYLIGHT1/2/3 still load. `/waypoint profile my_world` selects a manually named profile. Select a unique profile each time you join a world; no profile loads automatically. To recover the old shared file, run `/waypoint profile default` only in the intended world. Older clients cannot read an icon index above their own range. No server mod or data transmission.
- **Known limits:** no cross-mod placement negotiation with flight HUDs. The arrow appears only while an in-world HUD is available. World text labels use a small offset shadow and do not fully fade like the icons. Android touch and appearance are not validated by host CI.

Open the `waylight.smod` matching your Starling version or put it in the Starling folder, then **Options → Mods → Compile** and restart.
