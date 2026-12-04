# ADR-0106: 3D Skin Layers, the outer layer of player skins as voxels

Status: proposed (2026-12-04)
Deciders: project owner
Related: issue 32, ADR-0065 (built-in mods), ADR-0079 (1.7 animations),
ADR-0081 (capes)

## Context

In 1.8 the second skin layer is a box slightly larger than the body: seen up
close, hair, hoods and sleeves look flat. The built-in mod `skin_layers_3d`
(off by default) draws each opaque pixel of that layer as a voxel. The feature
list follows the Fabric mod "3D Skin Layers"; the code is written from the
issue, not from that mod.

## Decision

* **Voxel grid** (`umicraft-model/src/entity/skin_voxels.rs`, no GPU): the
  pixels of an outer box sit on the surface cells of a grid the size of the
  box. The two pixels of an edge share a cell, so the faces of the box join
  without a gap; a face of that cell whose own pixel is transparent shows the
  colour of the other one. A face against a neighbouring voxel is not emitted.
  Each face samples the centre of its texel. A pixel under the alpha test of
  the entity pass (0.1) draws nothing. Only 64x64 skins have voxels.
* **Voxel size** is a scale about the centre of the box, applied when the part
  is posed (1.10 to 1.25, default 1.15, one setting for the head and one for
  the body and limbs). The mesh does not depend on it.
* **Cache**: one mesh per skin and arm width, built the first time it is drawn
  with the mod on (not at download time, so the mod costs no mesh while off).
  New pixels in a slot drop the mesh. The client keeps its skins for the whole
  session, so nothing else unloads one. A frame transforms the cached vertices
  into one batch per skin whose buffer is kept from frame to frame: no rebuild,
  no vector per player and, once warm, no allocation for the voxels (the rest of
  the entity meshing allocates as before).
* **Level of detail**: past `lod_distance` blocks (default 12) from the camera
  to the feet of the player, or to a placed head, the flat layer is drawn. The
  inventory preview and item heads have no distance.
* **Armour and capes** are drawn over the layer: a part covered by an armour
  piece (head: helmet slot; body: chestplate or leggings; arms: chestplate;
  legs: leggings or boots) keeps its flat layer, since voxels reach further
  than some armour shells. Under a visible cape the jacket reaches no deeper
  than 1.125.
* **Fast render** leaves out, on the CPU, the faces turned away from the
  camera. They are hidden by the faces turned towards it, so the picture is the
  same and the frame has fewer vertices.

## Consequences

* With the mod off the player mesh is the one of before (test).
* Holes in a layer show the inner faces of the voxels around them.
* The cost with the mod on is in `docs/perf-log.md`.
* Evidence: `docs/assets/skin_layers_3d_{off,on}.png`, written by the ignored
  test `the_voxel_hat_and_jacket_change_the_picture` with
  `UMICRAFT_SKIN_DUMP` set to a folder. Not compared with the Fabric mod, nor
  tried on a live server.
