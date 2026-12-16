# Ready-to-paste Sunrise issues

## Mod API: Share a stock structure-block size and offset policy

**Request:** Supply a server-authoritative policy for max size and signed offset per axis, defaulting to 48, using one policy in client field validation, packet construction/decoding, server validation, NBT round-trip and save/load/detect. Inputs: dimension, position, operation, player permission context, requested dimensions/offset. Output: validated limits or typed rejection; preserve vanilla permissions and negotiate larger fields only when both sides support them (including signed-byte wire fields if applicable).

**Vanilla anchors:** `StructureBlockEditScreen`, `ServerboundSetStructureBlockPacket`, `ServerGamePacketListenerImpl.handleSetStructureBlock`, `StructureBlockEntity.loadAdditional`, `saveStructure`, `loadStructure`, `detectSize`.

## Mod API: Override the stock structure-block outline view distance

**Request:** Add a client query for the existing outline, not the custom block entity renderer. Inputs: structure block position, level, native bounds, current render mode and default distance. Output: finite bounded replacement distance for native outline culling, respecting visibility, permissions and world state. Keep the existing vanilla screen and gizmos.

**Vanilla anchors:** `StructureBlockRenderer.getViewDistance` and bounding-box submission. Current `block_entity_view_distance` and `block_entity_render_bounding_box` declarations scope to mod block entities, not this stock outline.

## Mod API: Index stock structure corners and override Detect Size

**Request:** Expose authoritative structure corner add/remove/rename/mode-change and chunk load/unload notifications with world identity, block position, old and new structure name and mode. Add a pre-Detect Size callback with world, initiating position, name and configured radius; accept a candidate interior box or a fallback to stock detection. Validate the box, including dimensions/offset and world bounds, before committing it. Allow seeded enumeration of existing loaded corner records on join so a cache is correct after reload.

**Vanilla anchor:** `StructureBlockEntity.detectSize` and its corner lookup. Generic block-change events cannot cover in-place name/mode changes or replace detection.

## Mod API: Register an operator-only creative category

**Request:** Allow stable mod tab ID, localized title, icon and ordered item IDs/variants as registration inputs. Output a registered category handle that works with `build_creative_mode_tab_contents`. Provide an operator-only visibility profile without granting inventory privileges. Needed for structure block, structure void, jigsaw, barrier, light and command-block variants. Editing existing tabs is not sufficient.

**Vanilla anchors:** `CreativeModeTab.Builder`, `CreativeModeTabs` registration; keep server-authoritative creative slot permissions.

## Mod API: Configure bounds for built-in jigsaw depth and distance

**Request:** Expose a validated limit policy for built-in jigsaw assembly without replacing its structure type. Inputs: server/world, built-in codec limits and requested max depth and distance. Output: finite bounded limits applied consistently to codec validation, `/place jigsaw`, jigsaw blocks and pool assembly; defaults unchanged. Related: Sunrise #4921.

**Vanilla anchors:** `JigsawStructure.CODEC`, `JigsawPlacement.addPieces`, `JigsawBlockEntity.generate`, `PlaceCommand.placeJigsaw`.

## Mod API: Gate and observe stock structure save/load jobs

**Request:** Before allocation or edits, expose operation type, rotation-adjusted size, offset, dimension, actor (or redstone origin), and checked volume. Return allow, confirm with a translatable numeric volume, or deny. Provide a bounded per-tick job or progress/cancel callbacks reporting processed/total cells and a terminal result. Revalidate after confirmation and after world/permission changes. Apply the cap to packet, redstone and template-derived sizes on the server; never rely on the UI alone.

**Vanilla anchors:** `StructureBlockEntity.saveStructure` / `loadStructure`, `StructureTemplate.fillFromWorld` / `placeInWorld`.
