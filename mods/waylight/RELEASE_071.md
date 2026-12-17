# Waylight 0.7.1

- Added a deeper blue-green dashboard, inset color-tinted icon wells and a quiet accent line on the selected waypoint. The accent respects Reduce effects. Improved spacing between header labels, row counts and the selected icon. An empty profile now hints how to add its first waypoint.
- The editor uses the same refreshed header. No changes to tap targets, scrolling, file format, world drawing or commands.
- Builds from one source tree for two pins: `dist/waylight.smod` targets **Starling v0.9.2** (`4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef`), while `dist/starling-0.9.3/waylight.smod` targets **Starling v0.9.3** (`e8f7d1528fd3384287110e52b62f770e0bae0df6`). The alternate build does not retarget any other mods.
- Validation: run `python3 tools/test_tooling.py` and `python3 tools/build_waylight_093.py --check-sdk`; Mods CI also verifies the normal package and its pinned SDK. Rendering on a Galaxy A05 still requires an in-game check.
