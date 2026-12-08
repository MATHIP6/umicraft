// SPDX-License-Identifier: MIT OR Apache-2.0

//! The game thread entity store: owns all active non-local entities and
//! produces interpolated render snapshots.

use std::collections::BTreeMap;

use std::sync::Arc;

use glam::{DVec3, Vec3};
use umicraft_protocol::packets::play::clientbound::{EntityEffect, RemoveEntityEffect};
use umicraft_protocol::packets::play::Metadata;

use crate::particles::MobBody;
use crate::physics::EYE_HEIGHT;
use crate::shapes::BlockSource;
use crate::view::ViewEffects;
use crate::RenderState;

use super::boat::RiderInput;
use super::meta::HorseMeta;
use super::{
    BedPose, BodyYaw, EntityFlags, EntityFrameData, EntityId, EntityItem, EntityKind, EntityRecord,
    EntityRenderSnapshot, MobState, PlayerProfile, Variant,
};

/// Data watcher entry of the entity flags (MCP `Entity.entityInit`).
/// Ticks one flash of a lightning bolt lasts here; the bolt is redrawn with a
/// new shape at each flash.
pub const LIGHTNING_FLASH_TICKS: u32 = 3;

const ENTITY_FLAGS: u8 = 0;
/// The `data` of the spawn packet of a TNT minecart (`EntityMinecart.EnumMinecartType`).
const TNT_CART: i32 = 3;
/// Data watcher entry of the player skin parts (MCP `EntityPlayer.entityInit`).
const PLAYER_SKIN_PARTS: u8 = 10;
/// Data watcher entry of the health (MCP `EntityLivingBase.entityInit`).
const LIVING_HEALTH: u8 = 6;

/// The limb swing amplitude a hurt entity jolts to
/// (MCP `EntityLivingBase.handleStatusUpdate`, `limbSwingAmount = 1.5`).
const HURT_LIMB_AMOUNT: f32 = 1.5;

/// A thrown object that met a block: what it was and where it was before the
/// step that crossed the block (MCP `onImpact` reads `posX`, `posY`, `posZ`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectImpact {
    /// The kind of the object (snowball, egg, pearl...).
    pub kind: EntityKind,
    /// Where it was.
    pub position: DVec3,
}

/// The storage and simulation of non-local entities on the game thread.
#[derive(Debug, Clone, Default)]
pub struct EntityStore {
    entities: BTreeMap<EntityId, EntityRecord>,
    /// The bodies whose death fall ended in the last tick, for their puff.
    deaths: Vec<MobBody>,
    /// Where an ender dragon beat its wings in the last tick, for the sound.
    wing_beats: Vec<DVec3>,
    /// The thrown objects that met a block in the last tick.
    impacts: Vec<ObjectImpact>,
    /// The local player, whose body is not stored here, and its feet: what
    /// a mob that watches it looks at.
    viewer: Option<(EntityId, DVec3)>,
}

impl EntityStore {
    /// Creates an empty entity store.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entities: BTreeMap::new(),
            deaths: Vec::new(),
            wing_beats: Vec::new(),
            impacts: Vec::new(),
            viewer: None,
        }
    }

    /// Number of tracked entities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Returns true if no entities are currently tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// The kind of a tracked entity.
    #[must_use]
    pub fn kind(&self, id: EntityId) -> Option<EntityKind> {
        self.entities.get(&id).map(|entity| entity.kind)
    }

    /// The horse state of a tracked horse, donkey or mule.
    #[must_use]
    pub fn horse(&self, id: EntityId) -> Option<HorseMeta> {
        match self.entities.get(&id)?.meta.variant {
            Variant::Horse(horse) => Some(horse),
            _ => None,
        }
    }

    /// Clears all tracked entities.
    pub fn clear(&mut self) {
        self.entities.clear();
    }

    /// Spawns a remote player.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_player(
        &mut self,
        id: EntityId,
        uuid: [u8; 16],
        position: DVec3,
        yaw: f32,
        pitch: f32,
        held: Option<EntityItem>,
        flags: EntityFlags,
    ) {
        let mut record = EntityRecord::new(id, EntityKind::Player, position, yaw, pitch);
        record.uuid = Some(uuid);
        record.held = held;
        record.flags = flags;
        self.entities.insert(id, record);
    }

    /// Spawns a mob.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_mob(
        &mut self,
        id: EntityId,
        mob_type: u8,
        position: DVec3,
        yaw: f32,
        pitch: f32,
        head_yaw: f32,
        velocity: Vec3,
        flags: EntityFlags,
    ) {
        let kind = EntityKind::from_mob_type(mob_type);
        let mut record = EntityRecord::new(id, kind, position, yaw, pitch);
        record.head_yaw = head_yaw;
        record.previous_head_yaw = head_yaw;
        // MCP `handleSpawnMob`: `renderYawOffset = rotationYawHead = head`.
        record.body_yaw = BodyYaw::new(head_yaw);
        record.velocity = velocity;
        record.flags = flags;
        self.entities.insert(id, record);
    }

    /// Spawns an object or item.
    ///
    /// `data` is the object-specific integer of `Spawn Object`; for an item
    /// frame it is the wall direction (MCP `EntityHanging.facingDirection`
    /// horizontal index), clamped to `0..=3`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_object(
        &mut self,
        id: EntityId,
        object_type: u8,
        position: DVec3,
        pitch: f32,
        yaw: f32,
        velocity: Vec3,
        data: i32,
    ) {
        let kind = EntityKind::from_object_type(object_type);
        // `EntityLeashKnot.updateBoundingBox`: the knot sits on the middle of
        // its fence block.
        let position = if kind == EntityKind::LeashKnot {
            position.floor() + DVec3::splat(0.5)
        } else {
            position
        };
        let mut record = EntityRecord::new(id, kind, position, yaw, pitch);
        record.velocity = velocity;
        record.object_data = data;
        if kind == EntityKind::ItemFrame {
            record.frame_direction = data.clamp(0, 3) as u8;
        }
        if kind == EntityKind::FishHook {
            // MCP `NetHandlerPlayClient.handleSpawnObject`: the bobber
            // registers itself on its angler (`fishEntity`).
            if let Some(angler) = self.entities.get_mut(&EntityId(data)) {
                angler.bobber = Some(id);
            }
        }
        self.entities.insert(id, record);
    }

    /// Spawns an experience orb worth `count` (`Spawn Experience Orb`).
    pub fn spawn_xp_orb(&mut self, id: EntityId, position: DVec3, count: i16) {
        let mut record = EntityRecord::new(id, EntityKind::XpOrb, position, 0.0, 0.0);
        record.object_data = i32::from(count);
        self.entities.insert(id, record);
    }

    /// Seats `rider` on `vehicle`, or stands it up when `vehicle` is `None`
    /// (`Attach Entity` with leash 0). The seat is followed in [`Self::tick`].
    ///
    /// As `NetHandlerPlayClient.handleEntityAttach` and `Entity.mountEntity`
    /// do: a rider the client does not track is ignored, a vehicle it does not
    /// track makes the call a dismount, and a mount that would seat the
    /// vehicle on its own rider, however far up the chain, is refused. The
    /// local player, which is not tracked here, goes through [`Self::board`].
    pub fn attach(&mut self, rider: EntityId, vehicle: Option<EntityId>) {
        // Anyone but the local player boarding a boat makes it an empty boat
        // for the client again (`setIsBoatEmpty(true)`), even when the rider
        // is unknown.
        if let Some(boat) = vehicle
            .and_then(|id| self.entities.get_mut(&id))
            .filter(|entity| entity.kind == EntityKind::Boat)
        {
            boat.boat.driven = false;
        }
        if !self.entities.contains_key(&rider) {
            return;
        }
        let Some(vehicle) = vehicle.filter(|id| self.entities.contains_key(id)) else {
            self.dismount(rider);
            return;
        };
        let mut seat = self
            .entities
            .get(&vehicle)
            .and_then(|record| record.vehicle);
        for _ in 0..self.entities.len() {
            match seat {
                Some(id) if id == rider => return,
                Some(id) => seat = self.entities.get(&id).and_then(|record| record.vehicle),
                None => break,
            }
        }
        if let Some(record) = self.entities.get_mut(&rider) {
            record.vehicle = Some(vehicle);
        }
    }

    /// Where a rider of `vehicle` stands when it leaves it, `None` when the
    /// vehicle is not tracked ([`crate::riding::dismount_position`]).
    #[must_use]
    pub fn dismount_point(&self, vehicle: EntityId) -> Option<DVec3> {
        self.entities
            .get(&vehicle)
            .map(crate::riding::dismount_position)
    }

    /// `Entity.mountEntity(null)`: the rider leaves its vehicle and is put
    /// right over it, where it stays until it moves or falls. Nothing happens
    /// to an entity that rides nothing.
    fn dismount(&mut self, rider: EntityId) {
        let Some(vehicle) = self.entities.get(&rider).and_then(|record| record.vehicle) else {
            return;
        };
        let top = self
            .entities
            .get(&vehicle)
            .map(crate::riding::dismount_position);
        if let Some(record) = self.entities.get_mut(&rider) {
            record.vehicle = None;
            if let Some(top) = top {
                // `setLocationAndAngles` also sets the previous position, so
                // the rider does not glide there; the target is reset so it
                // does not glide back to where the server last said it was.
                record.position = top;
                record.previous_position = top;
                record.target_position = top;
            }
        }
    }

    /// Sends the entity `item` flying to `collector` (`Collect Item`), half a
    /// block over its feet; `local` is where the local player is, who is not
    /// tracked. Returns the kind and position of the item, where the pickup
    /// sound plays; an item that is not tracked is ignored (`None`).
    pub fn collect(
        &mut self,
        item: EntityId,
        collector: EntityId,
        local: DVec3,
    ) -> Option<(EntityKind, DVec3)> {
        let target = self
            .entities
            .get(&collector)
            .map_or(local, |record| record.position)
            + DVec3::Y * 0.5;
        let record = self.entities.get_mut(&item)?;
        record.collecting = Some(super::record::Collecting {
            start: record.position,
            target,
            ticks: 0,
        });
        Some((record.kind, record.position))
    }

    /// Ties `entity` to `holder`, or frees it when `holder` is `None`
    /// (`Attach Entity` with leash 1).
    pub fn set_leash(&mut self, entity: EntityId, holder: Option<EntityId>) {
        if let Some(record) = self.entities.get_mut(&entity) {
            record.leash = holder;
        }
    }

    /// Spawns a lightning bolt (`Spawn Global Entity`, type 1). The reference
    /// draws its shape from a random seed the client picks; the id stands in.
    pub fn spawn_lightning(&mut self, id: EntityId, position: DVec3) {
        let mut record = EntityRecord::new(id, EntityKind::Lightning, position, 0.0, 0.0);
        record.object_data = id.0.wrapping_mul(0x9E37_79B1_u32 as i32);
        self.entities.insert(id, record);
    }

    /// Whether a lightning bolt is alive, which flashes the sky
    /// (`EntityLightningBolt.onUpdate` on a client world).
    #[must_use]
    pub fn lightning_flashing(&self) -> bool {
        self.entities
            .values()
            .any(|entity| entity.kind == EntityKind::Lightning)
    }

    /// Spawns a painting on `block` facing `facing` (`Spawn Painting`). An
    /// unknown title is ignored: the reference would have no artwork to draw.
    pub fn spawn_painting(&mut self, id: EntityId, title: &str, block: [i32; 3], facing: u8) {
        let Some(index) = super::painting::art_index(title) else {
            return;
        };
        let centre = super::painting::centre(block, facing, &super::painting::ARTS[index]);
        // `EntityHanging.updateFacingWithBoundingBox`: the yaw is 90 per index.
        let mut record = EntityRecord::new(
            id,
            EntityKind::Painting,
            centre,
            f32::from(facing & 3) * 90.0,
            0.0,
        );
        record.object_data = index as i32;
        self.entities.insert(id, record);
    }

    /// Removes entities by network id.
    pub fn destroy(&mut self, entity_ids: &[i32]) {
        for &id in entity_ids {
            // `World.removeEntity`: whatever rides the entity is put over it.
            let riders: Vec<EntityId> = self
                .entities
                .iter()
                .filter(|(_, rider)| rider.vehicle == Some(EntityId(id)))
                .map(|(rider, _)| *rider)
                .collect();
            for rider in riders {
                self.dismount(rider);
            }
            self.entities.remove(&EntityId(id));
        }
        for angler in self.entities.values_mut() {
            if angler
                .bobber
                .is_some_and(|bobber| entity_ids.contains(&bobber.0))
            {
                angler.bobber = None;
            }
        }
    }

    /// The view of an entity for the spectator camera (`Camera`, 0x43).
    ///
    /// The eye sits at the player eye height above the interpolated feet;
    /// the view turns with the head yaw and the pitch (MCP
    /// `EntityRenderer.orientCamera` follows the view entity). `None` when
    /// the entity is not tracked, so the caller keeps the local view.
    #[must_use]
    pub fn camera_view(&self, id: EntityId, alpha: f32) -> Option<RenderState> {
        let record = self.entities.get(&id)?;
        let alpha_f64 = f64::from(alpha.clamp(0.0, 1.0));
        let feet = record.previous_position.lerp(record.position, alpha_f64);
        let eye = feet + DVec3::Y * EYE_HEIGHT;
        let lerp = |from: f32, to: f32| from + (to - from) * alpha.clamp(0.0, 1.0);
        Some(RenderState {
            position: eye,
            eye,
            orbit_start: Vec3::ZERO,
            yaw: lerp(record.previous_head_yaw, record.head_yaw).to_radians(),
            pitch: lerp(record.previous_pitch, record.pitch).to_radians(),
            on_ground: record.on_ground,
            effects: ViewEffects::default(),
        })
    }

    /// The feet position of a rider seated on the tracked entity `id`, `None`
    /// when the vehicle is not tracked.
    #[must_use]
    pub fn rider_feet(&self, id: EntityId) -> Option<DVec3> {
        self.entities.get(&id).map(crate::riding::rider_feet)
    }

    /// Applies a relative movement delta to an entity (`Entity Relative Move`).
    ///
    /// The rotation is retargeted to the current one, which stops a turn in
    /// progress (MCP `handleEntityMovement`).
    pub fn move_relative(&mut self, id: EntityId, delta: DVec3, on_ground: bool) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.server_position += delta;
            entity.retarget(entity.server_position, entity.yaw, entity.pitch, on_ground);
        }
    }

    /// Updates entity orientation (`Entity Look`).
    pub fn look(&mut self, id: EntityId, yaw: f32, pitch: f32, on_ground: bool) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.retarget(entity.server_position, yaw, pitch, on_ground);
        }
    }

    /// Updates entity position delta and orientation (`Entity Look And
    /// Relative Move`).
    pub fn look_move(&mut self, id: EntityId, delta: DVec3, yaw: f32, pitch: f32, on_ground: bool) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.server_position += delta;
            entity.retarget(entity.server_position, yaw, pitch, on_ground);
        }
    }

    /// Teleports an entity to an absolute location (`Entity Teleport`).
    ///
    /// Interpolated like a relative move (3 ticks, more for boats and
    /// minecarts), as in vanilla.
    pub fn teleport(
        &mut self,
        id: EntityId,
        position: DVec3,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    ) {
        let ridden = self.has_rider(id);
        if let Some(entity) = self.entities.get_mut(&id) {
            if entity.kind == EntityKind::Boat && (ridden || entity.boat.boarded) {
                entity.server_position = position;
                entity.on_ground = on_ground;
                entity.snap_to(position, yaw, pitch);
            } else {
                entity.teleport_to(position, yaw, pitch, on_ground);
            }
        }
    }

    /// Whether a tracked entity rides `vehicle`.
    fn has_rider(&self, vehicle: EntityId) -> bool {
        self.entities
            .values()
            .any(|entity| entity.vehicle == Some(vehicle))
    }

    /// The local player boarded `vehicle`, or left its vehicle (`None`). A
    /// boat it boards is driven by the client from now on, and stays so after
    /// it leaves (MCP `handleEntityAttach`: `setIsBoatEmpty(false)`).
    pub fn board(&mut self, vehicle: Option<EntityId>) {
        for entity in self.entities.values_mut() {
            entity.boat.boarded = false;
        }
        if let Some(boat) = vehicle
            .and_then(|id| self.entities.get_mut(&id))
            .filter(|entity| entity.kind == EntityKind::Boat)
        {
            boat.boat.driven = true;
            boat.boat.boarded = true;
            boat.interpolation_steps = 0;
        }
    }

    /// Runs one tick of every boat the client drives
    /// ([`super::boat::BoatMotion::drive`]); `rider` holds the keys of the local
    /// player for the boat it rides. Call it before [`Self::tick`], which
    /// leaves these boats alone.
    pub fn drive_boats<S: BlockSource + ?Sized>(&mut self, rider: Option<RiderInput>, world: &S) {
        for entity in self.entities.values_mut() {
            if entity.kind != EntityKind::Boat || !entity.boat.driven {
                continue;
            }
            entity.begin_tick();
            let keys = rider.filter(|_| entity.boat.boarded);
            let driven =
                entity
                    .boat
                    .drive(entity.position, entity.yaw, entity.on_ground, keys, world);
            entity.position = driven.position;
            entity.target_position = driven.position;
            entity.yaw = driven.yaw;
            entity.target_yaw = driven.yaw;
            entity.pitch = 0.0;
            entity.target_pitch = 0.0;
            entity.on_ground = driven.on_ground;
        }
    }

    /// Sets an entity's head yaw (`Entity Head Look`); applied at once, not
    /// glided (MCP `handleEntityHeadLook`).
    pub fn set_head_yaw(&mut self, id: EntityId, head_yaw: f32) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.head_yaw = head_yaw;
        }
    }

    /// Sets an entity's velocity; a boat also drifts with it
    /// (`EntityBoat.setVelocity` sets the motion too).
    pub fn set_velocity(&mut self, id: EntityId, velocity: Vec3) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.velocity = velocity;
            entity.boat.set_velocity(velocity);
        }
    }

    /// Merges a data watcher list into an entity: the visual flags (entry
    /// 0 and, for players, the skin parts in entry 10) and the typed
    /// metadata. A health of zero or less starts the death fall, as in
    /// vanilla (MCP `EntityLivingBase.onUpdate` on a dead entity).
    ///
    /// The list holds only the entries that changed; the others keep their
    /// value.
    pub fn apply_metadata(&mut self, id: EntityId, metadata: &Metadata) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        if let Some(flags) = metadata.get_byte(ENTITY_FLAGS) {
            entity.flags.flags = flags;
        }
        if entity.kind == EntityKind::Player {
            if let Some(parts) = metadata.get_byte(PLAYER_SKIN_PARTS) {
                entity.flags.skin_parts = parts;
            }
        }
        entity.meta.apply(entity.kind, metadata);
        // The dragon does not fall: it stays for 200 ticks while it dies
        // (`EntityDragon.onDeathUpdate` replaces the death of the base class).
        if entity.kind.is_living()
            && entity.kind != EntityKind::Dragon
            && metadata.get_float(LIVING_HEALTH).is_some_and(|h| h <= 0.0)
        {
            entity.animation.die();
        }
    }

    /// Adds the effect of an `Entity Effect` packet to its entity, merged like the
    /// local player's ([`Effects::apply`](crate::server::effects::Effects::apply)). An unknown id is ignored.
    pub fn apply_effect(&mut self, packet: &EntityEffect) {
        if let Some(entity) = self.entities.get_mut(&EntityId(packet.entity_id)) {
            entity.effects.apply(packet);
        }
    }

    /// Removes the effect of a `Remove Entity Effect` packet from its entity.
    pub fn remove_effect(&mut self, packet: &RemoveEntityEffect) {
        if let Some(entity) = self.entities.get_mut(&EntityId(packet.entity_id)) {
            entity.effects.remove(packet.effect_id);
        }
    }

    /// Gives every tracked player with `uuid` a profile (name, skin, cape).
    ///
    /// Used when a player spawns before or after its tab list entry.
    pub fn set_profile(&mut self, uuid: [u8; 16], profile: PlayerProfile) {
        let profile = Arc::new(profile);
        for entity in self.entities.values_mut() {
            if entity.uuid == Some(uuid) {
                entity.profile = Some(Arc::clone(&profile));
            }
        }
    }

    /// Recomputes the name tag of every player and named mob with `rules`,
    /// which maps an entity to its tag text (see [`nametag`](super::nametag)).
    ///
    /// Called before each frame is published, because teams change at any
    /// time; the tag text is shared, so an unchanged tag costs nothing.
    pub fn refresh_name_tags(&mut self, rules: impl Fn(&EntityRecord) -> Option<String>) {
        for entity in self.entities.values_mut() {
            let tag = rules(entity);
            if entity.name_tag.as_deref() != tag.as_deref() {
                entity.name_tag = tag.map(Arc::from);
            }
        }
    }

    /// Marks which players are in spectator mode, as the tab list says
    /// (`is_spectator` takes the UUID of a player).
    pub fn refresh_spectators(&mut self, is_spectator: impl Fn(&[u8; 16]) -> bool) {
        for entity in self.entities.values_mut() {
            entity.spectator = entity.uuid.as_ref().is_some_and(&is_spectator);
        }
    }

    /// Marks which entities the local player sees as ghosts when they are
    /// invisible, as their team says (`sees` gets the entity).
    pub fn refresh_ghosts(&mut self, sees: impl Fn(&EntityRecord) -> bool) {
        for entity in self.entities.values_mut() {
            entity.ghost_visible = sees(entity);
        }
    }

    /// Updates an entity's visual flags.
    pub fn set_flags(&mut self, id: EntityId, flags: EntityFlags) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.flags = flags;
        }
    }

    /// Updates a piece of worn armour: `slot` is the `Entity Equipment` slot
    /// (1 boots to 4 helmet); other slots are ignored.
    pub fn set_armor(&mut self, id: EntityId, slot: i16, item: Option<EntityItem>) {
        let Some(index) = usize::try_from(slot - 1).ok().filter(|&i| i < 4) else {
            return;
        };
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.armor[index] = item;
        }
    }

    /// Updates the stack an entity holds in its hand.
    pub fn set_held(&mut self, id: EntityId, held: Option<EntityItem>) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.held = held;
            // MCP `EntityOtherPlayerMP.onUpdate`: a use of another item
            // starts over.
            entity.use_ticks = 0;
        }
    }

    /// Sets the dropped stack of an item entity or the stack inside a frame.
    pub fn set_item(&mut self, id: EntityId, item: Option<EntityItem>) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.item = item;
        }
    }

    /// Sets the rotation step of the item inside a frame (masked to `0..=7`).
    pub fn set_frame_rotation(&mut self, id: EntityId, rotation: u8) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.frame_rotation = rotation & 7;
        }
    }

    /// Sets an entity's health (from data watcher index 6).
    pub fn set_health(&mut self, id: EntityId, health: f32) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.health = Some(health);
        }
    }

    /// Borrows the tracked entity records.
    #[must_use]
    pub fn entities(&self) -> &BTreeMap<EntityId, EntityRecord> {
        &self.entities
    }

    /// Applies an `Entity Status` that animates: `2` hurts (and makes the
    /// legs jolt, MCP `handleStatusUpdate`), `3` kills, and the timers of
    /// [`super::MobState::status`] (a hop, a golem's swing or poppy, a wolf's
    /// shake, a sheep's grazing). Other codes are not animations and are
    /// ignored.
    pub fn status(&mut self, id: EntityId, status: i8) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        if entity.mob.status(status) {
            return;
        }
        match status {
            2 => {
                entity.limbs.amount = HURT_LIMB_AMOUNT;
                entity.animation.hurt_by_status();
            }
            3 if entity.kind != EntityKind::Dragon => entity.animation.die(),
            // MCP `EntitySquid.handleStatusUpdate`: the swim cycle restarts.
            19 if entity.kind == EntityKind::Squid => entity.animation.restart_squid_cycle(),
            // MCP `EntityPlayer.handleStatusUpdate`: the item use finished.
            9 => entity.use_ticks = 0,
            // MCP `EntityMinecartTNT.handleStatusUpdate`: the cart is lit.
            10 if entity.kind == EntityKind::Minecart && entity.object_data == TNT_CART => {
                entity.meta.ignite_cart();
            }
            _ => {}
        }
    }

    /// Applies an `Animation` packet: `0` swings the arm, `1` hurts, `2`
    /// wakes a sleeper. The critical-hit particles (`4`, `5`) belong to the
    /// particle system.
    pub fn play_animation(&mut self, id: EntityId, animation: u8) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        match animation {
            0 => entity.animation.swing_item(),
            1 => entity.animation.hurt(),
            2 => entity.animation.bed = None,
            _ => {}
        }
    }

    /// Puts a player to bed (`Use Bed`): the player lies at the head end of
    /// the bed block at `bed`, whose head points towards `facing`
    /// (`0` south, `1` west, `2` north, `3` east).
    pub fn sleep(&mut self, id: EntityId, bed: DVec3, facing: u8) {
        if let Some(entity) = self.entities.get_mut(&id) {
            let pose = BedPose::from_facing(facing);
            let position = bed + pose.head_offset.as_dvec3();
            entity.position = position;
            entity.previous_position = position;
            entity.target_position = position;
            entity.animation.bed = Some(pose);
        }
    }

    /// Advances the simulation by one tick (20 Hz): glide to the server
    /// position, then animate limbs and body (MCP `EntityLivingBase.onUpdate`).
    pub fn tick(&mut self) {
        for entity in self.entities.values_mut() {
            // A driven boat already moved this tick (`drive_boats`).
            if !(entity.kind == EntityKind::Boat && entity.boat.driven) {
                entity.begin_tick();
                entity.glide_to_target();
            }
            entity.animate();
            if entity.beat_wings() {
                self.wing_beats.push(entity.position);
            }
            entity.animation.tick();
            // Durations count down on the client too
            // (`EntityLivingBase.updatePotionEffects`).
            entity.effects.tick();
            if let Variant::Creeper(creeper) = &entity.meta.variant {
                // A lit creeper fuses whatever its state says.
                let state = if creeper.ignited { 1 } else { creeper.state };
                entity.animation.tick_fuse(state);
            }
            if entity.kind == EntityKind::Squid {
                entity.animation.tick_squid(entity.velocity, entity.id.0);
            }
            entity.tick_use();
            entity.meta.tick();
            entity.age_ticks = entity.age_ticks.saturating_add(1);
        }
        // `World.updateEntities`: a rider whose vehicle is gone is let go.
        let orphans: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, rider)| {
                rider
                    .vehicle
                    .is_some_and(|vehicle| !self.entities.contains_key(&vehicle))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in orphans {
            if let Some(rider) = self.entities.get_mut(&id) {
                rider.vehicle = None;
            }
        }
        // MCP `Entity.updateRidden`: a rider is put at the seat of its vehicle.
        let seats: Vec<(EntityId, DVec3)> = self
            .entities
            .iter()
            .filter_map(|(id, rider)| {
                let vehicle = self.entities.get(&rider.vehicle?)?;
                Some((*id, crate::riding::rider_position(vehicle, rider)))
            })
            .collect();
        for (id, feet) in seats {
            if let Some(rider) = self.entities.get_mut(&id) {
                rider.position = feet;
            }
        }
        self.track_wither_heads();
        self.track_guardian_eyes();
        for entity in self.entities.values_mut() {
            if let Some(flight) = entity.collecting.as_mut() {
                flight.ticks += 1;
                let fraction =
                    (f64::from(flight.ticks) / f64::from(super::record::Collecting::TICKS)).powi(2);
                entity.position = flight.start.lerp(flight.target, fraction);
            }
        }
        self.entities.retain(|_, entity| {
            entity
                .collecting
                .is_none_or(|flight| flight.ticks < super::record::Collecting::TICKS)
        });
        // `EntityLivingBase.onDeathUpdate`: at the end of its fall the body
        // goes up in a puff and is removed.
        self.deaths.extend(
            self.entities
                .values()
                .filter(|entity| entity.animation.is_finished())
                .filter_map(MobBody::of),
        );
        self.entities
            .retain(|_, entity| !entity.animation.is_finished());
    }

    /// Turns the side heads of each wither towards the entities they watch
    /// (`EntityWither.onLivingUpdate`). Only a tick with a wither in range
    /// looks anything up.
    fn track_wither_heads(&mut self) {
        let withers: Vec<(EntityId, [Option<DVec3>; 2])> = self
            .entities
            .values()
            .filter_map(|wither| match wither.meta.variant {
                Variant::Wither { targets, .. } => {
                    Some((wither.id, targets.map(|target| self.eyes_of(target))))
                }
                _ => None,
            })
            .collect();
        for (id, targets) in withers {
            if let Some(wither) = self.entities.get_mut(&id) {
                let (feet, body_yaw) = (wither.position, wither.body_yaw.offset);
                if let MobState::Wither(heads) = &mut wither.mob {
                    heads.track(feet, body_yaw, targets);
                }
            }
        }
    }

    /// Turns each guardian's pupil towards what it beams at, or the local
    /// player (MCP `ModelGuardian.setRotationAngles` watches the target, else
    /// the camera's entity).
    fn track_guardian_eyes(&mut self) {
        let viewer = self.viewer.and_then(|(id, _)| self.eyes_of(id.0));
        let guardians: Vec<(EntityId, DVec3)> = self
            .entities
            .values()
            .filter_map(|guardian| match guardian.meta.variant {
                Variant::Guardian { target, .. } => {
                    let watched = self.eyes_of(target).or(viewer)?;
                    Some((guardian.id, watched))
                }
                _ => None,
            })
            .collect();
        for (id, watched) in guardians {
            let Some(guardian) = self.entities.get_mut(&id) else {
                continue;
            };
            // `EntityGuardian.getEyeHeight`: half its height.
            let Some((_, height)) = crate::combat::hitbox::body_size(guardian) else {
                continue;
            };
            let eyes = guardian.position + DVec3::new(0.0, height * 0.5, 0.0);
            let (yaw, pitch) = (guardian.head_yaw, guardian.pitch);
            if let MobState::Guardian(swim) = &mut guardian.mob {
                swim.look_at(eyes, yaw, pitch, watched);
            }
        }
    }

    /// Tells the store where the local player stands before a tick: its body
    /// lives outside the store, yet a wither may watch it.
    pub fn set_viewer(&mut self, id: EntityId, feet: DVec3) {
        self.viewer = Some((id, feet));
    }

    /// Where the eyes of the entity `id` are (MCP `posY + getEyeHeight()`:
    /// 1.62 for a player, 0.85 of the height otherwise), if it is tracked.
    fn eyes_of(&self, id: i32) -> Option<DVec3> {
        if id <= 0 {
            return None;
        }
        if let Some((_, feet)) = self.viewer.filter(|(viewer, _)| viewer.0 == id) {
            return Some(feet + DVec3::new(0.0, EYE_HEIGHT, 0.0));
        }
        let entity = self.entities.get(&EntityId(id))?;
        let eye = if entity.kind == EntityKind::Player {
            EYE_HEIGHT
        } else {
            crate::combat::hitbox::body_size(entity)?.1 * 0.85
        };
        Some(entity.position + DVec3::new(0.0, eye, 0.0))
    }

    /// Where the beam of `guardian` ends this tick: the middle of the height
    /// of the living entity it beams at, the local player included
    /// (`getTargetedEntity`, `posY + height * 0.5`). `None` without a
    /// target, or with one that is not tracked.
    #[must_use]
    pub fn beam_end(&self, guardian: &EntityRecord) -> Option<DVec3> {
        let Variant::Guardian { target, .. } = guardian.meta.variant else {
            return None;
        };
        if target == 0 {
            return None;
        }
        if let Some((_, feet)) = self.viewer.filter(|(viewer, _)| viewer.0 == target) {
            return Some(feet + DVec3::Y * (crate::physics::PLAYER_HEIGHT * 0.5));
        }
        let entity = self.entities.get(&EntityId(target))?;
        if !entity.kind.is_living() {
            return None;
        }
        let (_, height) = crate::combat::hitbox::body_size(entity)?;
        Some(entity.position + DVec3::Y * (height * 0.5))
    }

    /// Takes the places where an ender dragon beat its wings since the last
    /// call, each of which plays the wing sound.
    pub fn drain_wing_beats(&mut self) -> std::vec::Drain<'_, DVec3> {
        self.wing_beats.drain(..)
    }

    /// Takes the bodies whose death fall ended since the last call: each
    /// goes up in a puff of smoke (`ParticleEngine::spawn_death_puff`).
    pub fn drain_deaths(&mut self) -> std::vec::Drain<'_, MobBody> {
        self.deaths.drain(..)
    }

    /// Takes the impacts of thrown objects since the last call, for their
    /// particles (`ParticleEngine::spawn_impact`).
    pub fn drain_impacts(&mut self) -> std::vec::Drain<'_, ObjectImpact> {
        self.impacts.drain(..)
    }

    /// Advances the objects the client simulates (dropped items, falling
    /// blocks, arrows, projectiles) and the guardians' swimming, which needs
    /// the water, by one tick, with the collisions of `world`.
    /// Call it right after [`Self::tick`].
    pub fn tick_objects<S: crate::shapes::BlockSource + ?Sized>(&mut self, world: &S) {
        let targets = super::objects::arrow_targets(self.entities.values());
        let mut vanished = Vec::new();
        for entity in self.entities.values_mut() {
            // `World.updateEntities` skips a rider: its vehicle puts it at the
            // seat, so an item on a hologram mount does not fall.
            if entity.collecting.is_none()
                && entity.vehicle.is_none()
                && super::objects::step(entity, world, &targets) == super::objects::Fate::Vanishes
            {
                vanished.push(entity.id);
            }
            swim_guardian(entity, world);
            if let Some(position) = entity.impact.take() {
                self.impacts.push(ObjectImpact {
                    kind: entity.kind,
                    position,
                });
            }
        }
        for id in vanished {
            self.entities.remove(&id);
        }
        // `EntityLightningBolt.onUpdate`: the bolt flashes one to three times
        // and dies; the number of ticks it takes is random, so it is spread
        // over the id here.
        self.entities.retain(|id, entity| {
            entity.kind != EntityKind::Lightning
                || entity.age_ticks <= LIGHTNING_FLASH_TICKS * (3 + id.0.rem_euclid(3) as u32)
        });
    }

    /// Produces interpolated render snapshots for all tracked entities.
    ///
    /// `alpha` is the partial tick fraction in `0.0..=1.0`. Positions are in
    /// world coordinates (the render thread interpolates the frame data
    /// itself, relative to its render origin).
    #[must_use]
    pub fn snapshots(&self, alpha: f32) -> Vec<EntityRenderSnapshot> {
        self.entities
            .values()
            .map(|entity| entity.frame_data().interpolate(alpha, DVec3::ZERO))
            .collect()
    }

    /// Produces per-entity interpolation data for the render thread.
    ///
    /// Unlike [`snapshots`](Self::snapshots), this carries both previous and
    /// current tick states so the render thread can interpolate at any sub-tick
    /// fraction without pre-baking the alpha on the game thread.
    #[must_use]
    pub fn frame_data(&self) -> Vec<EntityFrameData> {
        let mut frames: Vec<EntityFrameData> = self
            .entities
            .values()
            .map(EntityRecord::frame_data)
            .collect();
        let rided: Vec<EntityId> = self
            .entities
            .values()
            .filter_map(|entity| entity.vehicle)
            .collect();
        for frame in &mut frames {
            frame.ridden = rided.contains(&frame.id);
        }
        frames
    }
}

/// One tick of a guardian's tail and spikes, which depend on the water it is
/// in, and of the charge of its beam. The reference tests its box shrunk by 0.4 vertically
/// (`Entity.isInWater`); the block at the middle of its height stands in.
fn swim_guardian<S: crate::shapes::BlockSource + ?Sized>(entity: &mut EntityRecord, world: &S) {
    let Variant::Guardian {
        moving,
        elder,
        target,
    } = entity.meta.variant
    else {
        return;
    };
    let Some((_, height)) = crate::combat::hitbox::body_size(entity) else {
        return;
    };
    let middle = entity.position + DVec3::new(0.0, height * 0.5, 0.0);
    let block = world.block(
        middle.x.floor() as i32,
        middle.y.floor() as i32,
        middle.z.floor() as i32,
    );
    let in_water = umicraft_world::fluid::Liquid::Water.contains(block);
    if let MobState::Guardian(swim) = &mut entity.mob {
        swim.tick(in_water, moving);
        swim.aim(target, elder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sword() -> EntityItem {
        EntityItem {
            item_id: 276,
            damage: 0,
            count: 1,
            nbt: None,
        }
    }

    #[test]
    fn effects_of_other_entities_are_kept_ticked_and_removed() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 2, 0);
        let speed = EntityEffect {
            entity_id: 1,
            effect_id: 1,
            amplifier: 1,
            duration: 100,
            hide_particles: 0,
        };
        store.apply_effect(&speed);
        store.apply_effect(&EntityEffect {
            entity_id: 42,
            ..speed
        });
        store.tick();
        let effects = &store.entities()[&EntityId(1)].effects;
        let active = effects.get(1).expect("speed kept");
        assert_eq!((active.amplifier, active.duration), (1, 99));
        store.remove_effect(&RemoveEntityEffect {
            entity_id: 1,
            effect_id: 1,
        });
        assert!(store.entities()[&EntityId(1)].effects.is_empty());
    }

    #[test]
    fn a_collected_item_flies_to_the_collector_and_goes() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 2, 0);
        store.collect(EntityId(1), EntityId(99), DVec3::new(0.0, 0.0, 9.0));
        // After one tick it has covered (1/3)^2 of the way to half a block over
        // the collector; after the third it is gone.
        store.tick();
        let at = store.snapshots(1.0)[0].position;
        assert!(
            (at - glam::Vec3::new(0.0, 0.5 / 9.0, 1.0)).length() < 1e-4,
            "{at}"
        );
        store.tick();
        store.tick();
        assert!(store.snapshots(1.0).is_empty());
    }

    #[test]
    fn collecting_reports_the_kind_and_place_of_a_known_entity_only() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 2, 0);
        store.spawn_xp_orb(EntityId(2), DVec3::new(4.0, 5.0, 6.0), 3);
        let collected = store.collect(EntityId(1), EntityId(99), DVec3::ZERO);
        assert_eq!(collected, Some((EntityKind::Item, DVec3::ZERO)));
        let orb = store.collect(EntityId(2), EntityId(99), DVec3::ZERO);
        assert_eq!(orb, Some((EntityKind::XpOrb, DVec3::new(4.0, 5.0, 6.0))));
        assert_eq!(store.collect(EntityId(7), EntityId(99), DVec3::ZERO), None);
    }

    fn spawn_dragon(store: &mut EntityStore) {
        store.spawn_mob(
            EntityId(5),
            63,
            DVec3::new(1.0, 80.0, 2.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            EntityFlags::default(),
        );
    }

    fn wing_beats_in(store: &mut EntityStore, ticks: usize) -> Vec<DVec3> {
        let mut beats = Vec::new();
        for _ in 0..ticks {
            store.tick();
            beats.extend(store.drain_wing_beats());
        }
        beats
    }

    #[test]
    fn a_flying_dragon_beats_its_wings_at_its_position() {
        let mut store = EntityStore::new();
        spawn_dragon(&mut store);
        let beats = wing_beats_in(&mut store, 10);
        assert_eq!(beats, vec![DVec3::new(1.0, 80.0, 2.0); 2]);
    }

    #[test]
    fn a_silent_or_dead_dragon_makes_no_wing_sound() {
        let mut silent = EntityStore::new();
        spawn_dragon(&mut silent);
        let watcher = umicraft_protocol::packets::play::metadata::WatchedObject {
            type_id: 0,
            index: 4,
            value: vec![1],
        };
        silent.apply_metadata(
            EntityId(5),
            &Metadata {
                objects: vec![watcher],
            },
        );
        assert!(wing_beats_in(&mut silent, 10).is_empty());

        let mut dead = EntityStore::new();
        spawn_dragon(&mut dead);
        dead.set_health(EntityId(5), 0.0);
        assert!(wing_beats_in(&mut dead, 10).is_empty());
    }

    #[test]
    fn a_rider_follows_the_seat_of_its_vehicle() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 1, 0);
        store.spawn_mob(
            EntityId(2),
            90,
            DVec3::new(5.0, 70.0, 5.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            crate::entity::EntityFlags::default(),
        );
        store.attach(EntityId(2), Some(EntityId(1)));
        store.tick();
        let snaps = store.snapshots(1.0);
        let rider = snaps.iter().find(|s| s.id == EntityId(2)).unwrap();
        assert!(rider.riding);
        // A boat at the origin seats the rider 0.4 along its yaw and 0.3 down
        // (a pig has no `getYOffset` of its own, a player would sit 0.35 lower).
        assert!((rider.position - glam::Vec3::new(0.4, -0.3, 0.0)).length() < 1e-4);
        store.attach(EntityId(2), None);
        store.tick();
        assert!(!store.snapshots(1.0).iter().any(|s| s.riding));
    }

    #[test]
    fn an_item_on_a_hologram_mount_stays_put_instead_of_falling() {
        struct Air;
        impl crate::shapes::BlockSource for Air {
            fn block(&self, _x: i32, _y: i32, _z: i32) -> umicraft_world::BlockState {
                umicraft_world::BlockState::AIR
            }
        }
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 66, 0);
        spawn_object_at_origin(&mut store, 2, 2, 0);
        store.attach(EntityId(2), Some(EntityId(1)));
        for _ in 0..20 {
            store.tick();
            store.tick_objects(&Air);
        }
        let snaps = store.snapshots(1.0);
        let item = snaps.iter().find(|s| s.id == EntityId(2)).unwrap();
        assert!(
            (item.position.y - 0.3125 * 0.75).abs() < 1e-4,
            "the item fell to {}",
            item.position.y
        );
        // Taken off its mount, it falls again.
        store.attach(EntityId(2), None);
        for _ in 0..20 {
            store.tick();
            store.tick_objects(&Air);
        }
        let snaps = store.snapshots(1.0);
        let item = snaps.iter().find(|s| s.id == EntityId(2)).unwrap();
        assert!(item.position.y < 0.0, "free again: {}", item.position.y);
    }

    /// A wither skull with an item on it, as a hologram item line.
    fn item_on_a_skull() -> EntityStore {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 66, 0);
        spawn_object_at_origin(&mut store, 2, 2, 0);
        store.attach(EntityId(2), Some(EntityId(1)));
        store.tick();
        store
    }

    struct Air;
    impl crate::shapes::BlockSource for Air {
        fn block(&self, _x: i32, _y: i32, _z: i32) -> umicraft_world::BlockState {
            umicraft_world::BlockState::AIR
        }
    }

    #[test]
    fn leaving_a_mount_puts_the_rider_over_it() {
        // `Entity.mountEntity(null)`: on top of the vehicle's hitbox, with no
        // glide from the old seat.
        let mut store = item_on_a_skull();
        store.attach(EntityId(2), None);
        let item = &store.entities[&EntityId(2)];
        assert_eq!(item.vehicle, None);
        assert!(
            (item.position.y - 0.3125).abs() < 1e-9,
            "{}",
            item.position.y
        );
        assert_eq!(item.previous_position, item.position);
        assert_eq!(item.target_position, item.position);
    }

    #[test]
    fn destroying_the_vehicle_lets_its_rider_go_and_fall() {
        let mut store = item_on_a_skull();
        store.destroy(&[1]);
        assert_eq!(store.entities[&EntityId(2)].vehicle, None);
        for _ in 0..10 {
            store.tick();
            store.tick_objects(&Air);
        }
        let y = store.entities[&EntityId(2)].position.y;
        assert!(y < 0.3125 - 0.1, "the item falls from the skull top: {y}");
    }

    #[test]
    fn attach_follows_handle_entity_attach_for_unknown_entities() {
        // An unknown rider is ignored.
        let mut store = item_on_a_skull();
        store.attach(EntityId(99), Some(EntityId(1)));
        assert!(!store.entities.contains_key(&EntityId(99)));
        // An unknown vehicle is `mountEntity(null)`: the item steps off.
        store.attach(EntityId(2), Some(EntityId(98)));
        assert_eq!(store.entities[&EntityId(2)].vehicle, None);
    }

    #[test]
    fn status_ten_lights_a_tnt_cart_only() {
        let mut store = EntityStore::new();
        for (id, data) in [(1, 3), (2, 1)] {
            store.spawn_object(EntityId(id), 10, DVec3::ZERO, 0.0, 0.0, Vec3::ZERO, data);
            store.status(EntityId(id), 10);
        }
        let fuse = |id| {
            store.entities[&EntityId(id)]
                .meta
                .cart()
                .map(|cart| cart.fuse)
        };
        assert_eq!(fuse(1), Some(80));
        assert_eq!(fuse(2), None);
        store.tick();
        assert_eq!(
            store.entities[&EntityId(1)]
                .meta
                .cart()
                .map(|cart| cart.fuse),
            Some(79)
        );
    }

    #[test]
    fn a_mount_that_seats_the_vehicle_on_its_rider_is_refused() {
        let mut store = EntityStore::new();
        for id in 1..=3 {
            spawn_object_at_origin(&mut store, id, 66, 0);
        }
        store.attach(EntityId(2), Some(EntityId(1)));
        store.attach(EntityId(3), Some(EntityId(2)));
        // 1 on 3 would close the loop 1 -> 3 -> 2 -> 1.
        store.attach(EntityId(1), Some(EntityId(3)));
        assert_eq!(store.entities[&EntityId(1)].vehicle, None);
        assert_eq!(store.entities[&EntityId(3)].vehicle, Some(EntityId(2)));
    }

    #[test]
    fn a_lightning_bolt_flashes_for_a_while_and_goes() {
        struct Air;
        impl crate::shapes::BlockSource for Air {
            fn block(&self, _x: i32, _y: i32, _z: i32) -> umicraft_world::BlockState {
                umicraft_world::BlockState::AIR
            }
        }
        let mut store = EntityStore::new();
        assert!(!store.lightning_flashing());
        store.spawn_lightning(EntityId(4), DVec3::new(1.0, 64.0, 1.0));
        assert!(store.lightning_flashing());
        for _ in 0..LIGHTNING_FLASH_TICKS * 3 {
            store.tick();
            store.tick_objects(&Air);
        }
        assert_eq!(store.snapshots(0.0).len(), 1, "still flashing");
        for _ in 0..LIGHTNING_FLASH_TICKS * 3 {
            store.tick();
            store.tick_objects(&Air);
        }
        assert!(store.snapshots(0.0).is_empty(), "gone");
        assert!(!store.lightning_flashing());
    }

    fn spawn_object_at_origin(store: &mut EntityStore, id: i32, object_type: u8, data: i32) {
        store.spawn_object(
            EntityId(id),
            object_type,
            DVec3::ZERO,
            0.0,
            0.0,
            Vec3::ZERO,
            data,
        );
    }

    #[test]
    fn an_item_frame_keeps_its_wall_direction() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 71, 3);
        spawn_object_at_origin(&mut store, 2, 71, 9);
        spawn_object_at_origin(&mut store, 3, 2, 3);
        let snaps = store.snapshots(0.0);
        assert_eq!(snaps[0].kind, EntityKind::ItemFrame);
        assert_eq!(snaps[0].frame_direction, 3);
        assert_eq!(
            snaps[1].frame_direction, 3,
            "clamped to the horizontal range"
        );
        assert_eq!(snaps[2].frame_direction, 0, "only frames use the data");
    }

    #[test]
    fn items_and_frame_rotations_reach_the_snapshot() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 71, 0);
        store.set_item(EntityId(1), Some(sword()));
        store.set_frame_rotation(EntityId(1), 11);
        let snap = &store.snapshots(0.0)[0];
        assert_eq!(snap.item, Some(sword()));
        assert_eq!(snap.frame_rotation, 3, "masked to 0..=7");

        store.set_item(EntityId(1), None);
        assert_eq!(store.snapshots(0.0)[0].item, None);
    }

    #[test]
    fn the_age_grows_with_ticks_and_the_alpha() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 2, 0);
        assert!(store.snapshots(0.25)[0].age - 0.25 < 1e-6);
        store.tick();
        store.tick();
        assert!((store.snapshots(0.5)[0].age - 2.5).abs() < 1e-6);
        let from_frame = store.frame_data()[0].interpolate(0.5, DVec3::ZERO);
        assert!((from_frame.age - 2.5).abs() < 1e-6);
    }

    #[test]
    fn the_age_saturates() {
        let mut store = EntityStore::new();
        spawn_object_at_origin(&mut store, 1, 2, 0);
        store
            .entities
            .get_mut(&EntityId(1))
            .expect("tracked")
            .age_ticks = u32::MAX;
        store.tick();
        assert_eq!(store.entities[&EntityId(1)].age_ticks, u32::MAX);
    }

    #[test]
    fn equipment_slots_one_to_four_fill_the_armor_boots_first() {
        let mut store = EntityStore::new();
        let id = EntityId(10);
        store.spawn_player(
            id,
            [1u8; 16],
            DVec3::ZERO,
            0.0,
            0.0,
            None,
            EntityFlags::default(),
        );
        store.set_armor(id, 4, Some(sword()));
        store.set_armor(id, 1, Some(sword()));
        store.set_armor(id, 5, Some(sword()));
        store.set_armor(id, 0, Some(sword()));
        let armor = &store.snapshots(0.0)[0].armor;
        assert!(armor[0].is_some() && armor[3].is_some());
        assert!(
            armor[1].is_none() && armor[2].is_none(),
            "slots 0 and 5 are not armour"
        );
        store.set_armor(id, 4, None);
        assert!(store.snapshots(0.0)[0].armor[3].is_none());
    }

    #[test]
    fn the_tab_list_decides_which_players_are_spectators() {
        let mut store = EntityStore::new();
        for (id, uuid) in [(1, [1u8; 16]), (2, [2u8; 16])] {
            store.spawn_player(
                EntityId(id),
                uuid,
                DVec3::ZERO,
                0.0,
                0.0,
                None,
                EntityFlags::default(),
            );
        }
        store.refresh_spectators(|uuid| uuid[0] == 2);
        let flags: Vec<bool> = store.snapshots(0.0).iter().map(|s| s.spectator).collect();
        assert_eq!(flags.iter().filter(|&&spectator| spectator).count(), 1);
        store.refresh_spectators(|_| false);
        assert!(store.snapshots(0.0).iter().all(|s| !s.spectator));
    }

    #[test]
    fn spawn_and_destroy_flow() {
        let mut store = EntityStore::new();
        assert!(store.is_empty());

        let player_id = EntityId(10);
        store.spawn_player(
            player_id,
            [1u8; 16],
            DVec3::new(10.0, 64.0, 20.0),
            90.0,
            0.0,
            Some(sword()), // diamond sword
            EntityFlags::default(),
        );

        assert_eq!(store.len(), 1);
        let snapshots = store.snapshots(0.5);
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].id, player_id);
        assert_eq!(snapshots[0].held, Some(sword()));

        store.destroy(&[10]);
        assert!(store.is_empty());
    }

    #[test]
    fn movement_smoothed_over_three_ticks() {
        let mut store = EntityStore::new();
        let mob_id = EntityId(20);
        store.spawn_mob(
            mob_id,
            54, // Zombie
            DVec3::new(0.0, 64.0, 0.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            EntityFlags::default(),
        );

        store.move_relative(mob_id, DVec3::new(3.0, 0.0, 0.0), true);

        // Tick 1: moves 1/3 of the remaining distance → position ≈ 1.0
        store.tick();
        let s1 = store.snapshots(1.0);
        assert!(
            (s1[0].position.x - 1.0).abs() < 1e-4,
            "tick 1: {}",
            s1[0].position.x
        );

        // Tick 2: moves 1/2 of the remaining 2.0 → position ≈ 2.0
        store.tick();
        let s2 = store.snapshots(1.0);
        assert!(
            (s2[0].position.x - 2.0).abs() < 1e-4,
            "tick 2: {}",
            s2[0].position.x
        );

        // Tick 3: moves the last 1.0 → position ≈ 3.0
        store.tick();
        let s3 = store.snapshots(1.0);
        assert!(
            (s3[0].position.x - 3.0).abs() < 1e-4,
            "tick 3: {}",
            s3[0].position.x
        );
    }

    #[test]
    fn sub_tick_interpolation() {
        let mut store = EntityStore::new();
        let mob_id = EntityId(20);
        store.spawn_mob(
            mob_id,
            54, // Zombie
            DVec3::new(0.0, 64.0, 0.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            EntityFlags::default(),
        );

        store.move_relative(mob_id, DVec3::new(3.0, 0.0, 0.0), true);
        store.tick();

        // After tick 1: prev=0.0, current=1.0 → alpha 0.5 gives 0.5
        let mid = store.snapshots(0.5);
        assert!((mid[0].position.x - 0.5).abs() < 1e-4);
    }

    #[test]
    fn the_camera_view_sits_at_the_eyes_of_the_entity() {
        let mut store = EntityStore::new();
        let id = EntityId(5);
        store.spawn_player(
            id,
            [2u8; 16],
            DVec3::new(1.0, 64.0, 2.0),
            90.0,
            45.0,
            None,
            EntityFlags::default(),
        );
        let view = store.camera_view(id, 1.0).expect("tracked entity");
        assert!((view.position.y - 65.62).abs() < 1e-4);
        assert!((view.position.x - 1.0).abs() < 1e-4);
        assert!((view.pitch - 45f32.to_radians()).abs() < 1e-4);
    }

    fn zombie(store: &mut EntityStore) -> EntityId {
        let id = EntityId(30);
        store.spawn_mob(
            id,
            54,
            DVec3::new(0.0, 64.0, 0.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            EntityFlags::default(),
        );
        id
    }

    #[test]
    fn a_teleport_is_interpolated_instead_of_snapping() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.teleport(id, DVec3::new(6.0, 64.0, 0.0), 0.0, 0.0, true);
        assert_eq!(store.snapshots(1.0)[0].position.x, 0.0);
        store.tick();
        assert!((store.snapshots(1.0)[0].position.x - 2.0).abs() < 1e-4);
    }

    #[test]
    fn a_head_look_applies_at_once() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.set_head_yaw(id, 50.0);
        assert_eq!(store.snapshots(1.0)[0].head_yaw, 50.0);
    }

    #[test]
    fn a_relative_move_stops_a_turn_in_progress() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.look(id, 90.0, 0.0, true);
        store.tick();
        let turned = store.snapshots(1.0)[0].yaw;
        store.move_relative(id, DVec3::ZERO, true);
        store.tick();
        store.tick();
        assert!((store.snapshots(1.0)[0].yaw - turned).abs() < 1e-4);
    }

    #[test]
    fn a_walking_mob_swings_its_limbs_in_the_snapshot() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.move_relative(id, DVec3::new(0.6, 0.0, 0.0), true);
        store.tick();
        let snapshot = &store.snapshots(1.0)[0];
        assert!(snapshot.limb_swing_amount > 0.0);
        assert!(snapshot.limb_swing > 0.0);
    }

    #[test]
    fn a_hurt_status_flashes_the_entity_and_jolts_its_legs() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.status(id, 2);
        let snapshot = &store.snapshots(1.0)[0];
        assert!(snapshot.hurt);
        assert_eq!(snapshot.limb_swing_amount, 1.5);
        for _ in 0..10 {
            store.tick();
        }
        assert!(!store.snapshots(1.0)[0].hurt);
    }

    #[test]
    fn a_death_status_removes_the_entity_after_the_fall() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.status(id, 3);
        store.tick();
        assert!(store.snapshots(0.0)[0].death_time > 0.0);
        for _ in 0..19 {
            store.tick();
        }
        assert!(store.is_empty());
    }

    #[test]
    fn a_body_whose_fall_ends_is_handed_out_once_for_its_puff() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.status(id, 3);
        for _ in 0..19 {
            store.tick();
        }
        assert_eq!(store.drain_deaths().count(), 0, "still falling");
        store.tick();
        let deaths: Vec<_> = store.drain_deaths().collect();
        assert_eq!(deaths.len(), 1);
        assert!((deaths[0].height - 1.95).abs() < 1e-6, "{:?}", deaths[0]);
        assert_eq!(store.drain_deaths().count(), 0);
    }

    #[test]
    fn a_status_starts_a_mob_timer_that_reaches_the_snapshot() {
        // Regression: statuses 1, 4, 8, 10 and 11 were dropped, so rabbits
        // never hopped, golems never swung, wolves never shook and sheep
        // never grazed.
        let mut store = EntityStore::new();
        let id = EntityId(31);
        store.spawn_mob(
            id,
            101,
            DVec3::new(0.0, 64.0, 0.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            EntityFlags::default(),
        );
        store.status(id, 1);
        store.tick();
        let snapshot = &store.snapshots(0.5)[0];
        assert!(
            matches!(snapshot.mob, super::super::MobPose::Rabbit { hop } if hop > 0.0),
            "{:?}",
            snapshot.mob
        );
    }

    #[test]
    fn a_wither_turns_a_side_head_towards_the_entity_it_watches() {
        // Regression: the side heads only copied the centre head.
        let mut store = EntityStore::new();
        let target = zombie(&mut store);
        let wither = EntityId(40);
        store.spawn_mob(
            wither,
            64,
            DVec3::new(0.0, 64.0, -20.0),
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            EntityFlags::default(),
        );
        if let Some(record) = store.entities.get_mut(&wither) {
            record.meta.variant = Variant::Wither {
                invulnerable: 0,
                targets: [target.0, 0],
            };
        }
        let heads = |store: &EntityStore| match store.entities[&wither].mob {
            MobState::Wither(heads) => heads,
            _ => super::super::mob_state::WitherHeads::default(),
        };
        store.tick();
        let first = heads(&store);
        for _ in 0..20 {
            store.tick();
        }
        let settled = heads(&store);
        assert_ne!(first.pitch[0], 0.0, "it looks down at the zombie");
        assert!(settled.pitch[0] > 0.0, "{settled:?}");
        assert_eq!(settled.pitch[1], 0.0, "the other head has no target");
        // The local player is not stored, but the store is told where it is.
        if let Some(record) = store.entities.get_mut(&wither) {
            record.meta.variant = Variant::Wither {
                invulnerable: 0,
                targets: [0, 99],
            };
        }
        store.set_viewer(EntityId(99), DVec3::new(0.0, 90.0, -20.0));
        store.tick();
        assert!(heads(&store).pitch[1] < 0.0, "it looks up at the player");
    }

    #[test]
    fn other_statuses_do_not_animate() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.status(id, 9);
        let snapshot = &store.snapshots(1.0)[0];
        assert!(!snapshot.hurt);
        assert_eq!(snapshot.death_time, 0.0);
    }

    #[test]
    fn an_animation_packet_swings_the_arm() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        store.play_animation(id, 0);
        store.tick();
        store.tick();
        assert!(store.snapshots(1.0)[0].swing_progress > 0.0);
    }

    #[test]
    fn a_sleeping_player_lies_in_the_bed_until_woken() {
        let mut store = EntityStore::new();
        let id = EntityId(7);
        store.spawn_player(
            id,
            [3u8; 16],
            DVec3::ZERO,
            0.0,
            0.0,
            None,
            EntityFlags::default(),
        );
        store.sleep(id, DVec3::new(10.0, 64.0, 20.0), 0);
        let asleep = &store.snapshots(1.0)[0];
        assert_eq!(asleep.bed.map(|bed| bed.orientation), Some(90.0));
        assert!((asleep.position.y - 64.6875).abs() < 1e-4);
        assert!((asleep.position.z - 20.9).abs() < 1e-4);
        store.play_animation(id, 2);
        assert!(store.snapshots(1.0)[0].bed.is_none());
    }

    fn watched(
        index: u8,
        type_id: u8,
        value: Vec<u8>,
    ) -> umicraft_protocol::packets::play::metadata::WatchedObject {
        umicraft_protocol::packets::play::metadata::WatchedObject {
            type_id,
            index,
            value,
        }
    }

    #[test]
    fn a_partial_metadata_update_keeps_the_other_flags() {
        let mut store = EntityStore::new();
        let id = EntityId(8);
        store.spawn_player(
            id,
            [4u8; 16],
            DVec3::ZERO,
            0.0,
            0.0,
            None,
            EntityFlags::new(0x02, 0x7F),
        );
        // Only the health changes: the sneak flag and the skin parts stay.
        let update = Metadata {
            objects: vec![watched(6, 3, 10.0f32.to_be_bytes().to_vec())],
        };
        store.apply_metadata(id, &update);
        let snapshot = &store.snapshots(1.0)[0];
        assert!(snapshot.flags.is_sneaking());
        assert_eq!(snapshot.flags.skin_parts, 0x7F);
        assert_eq!(snapshot.meta.living.health, 10.0);
    }

    #[test]
    fn zero_health_in_the_metadata_kills_the_entity() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        let update = Metadata {
            objects: vec![watched(6, 3, 0.0f32.to_be_bytes().to_vec())],
        };
        store.apply_metadata(id, &update);
        store.tick();
        assert!(store.snapshots(0.0)[0].death_time > 0.0);
    }

    #[test]
    fn the_skin_parts_entry_of_a_non_player_is_not_a_skin() {
        let mut store = EntityStore::new();
        let id = zombie(&mut store);
        let update = Metadata {
            objects: vec![watched(10, 0, vec![0x7F])],
        };
        store.apply_metadata(id, &update);
        assert_eq!(store.snapshots(0.0)[0].flags.skin_parts, 0);
    }

    #[test]
    fn a_profile_reaches_the_players_with_its_uuid_only() {
        let mut store = EntityStore::new();
        for (id, uuid) in [(1, [1u8; 16]), (2, [2u8; 16])] {
            store.spawn_player(
                EntityId(id),
                uuid,
                DVec3::ZERO,
                0.0,
                0.0,
                None,
                EntityFlags::default(),
            );
        }
        store.set_profile([2u8; 16], PlayerProfile::named("Alex"));
        let snapshots = store.snapshots(1.0);
        assert!(snapshots[0].profile.is_none());
        assert_eq!(
            snapshots[1].profile.as_ref().map(|p| &*p.name),
            Some("Alex")
        );
    }

    #[test]
    fn the_camera_view_of_an_unknown_entity_is_none() {
        assert!(EntityStore::new().camera_view(EntityId(9), 1.0).is_none());
    }

    #[test]
    fn the_use_of_the_held_item_is_counted_while_the_flag_is_set() {
        let mut store = EntityStore::new();
        let id = EntityId(3);
        store.spawn_player(
            id,
            [3; 16],
            DVec3::ZERO,
            0.0,
            0.0,
            Some(sword()),
            EntityFlags::default(),
        );
        store.tick();
        assert_eq!(store.snapshots(1.0)[0].use_ticks, 0);
        store.set_flags(id, EntityFlags::new(0x10, 0));
        (0..5).for_each(|_| store.tick());
        assert_eq!(store.snapshots(1.0)[0].use_ticks, 5);
        store.status(id, 9);
        assert_eq!(store.snapshots(1.0)[0].use_ticks, 0);
        store.tick();
        store.set_flags(id, EntityFlags::default());
        store.tick();
        assert_eq!(store.snapshots(1.0)[0].use_ticks, 0);
    }

    #[test]
    fn a_bobber_marks_its_angler_until_it_is_destroyed() {
        let mut store = EntityStore::new();
        store.spawn_player(
            EntityId(3),
            [3; 16],
            DVec3::ZERO,
            0.0,
            0.0,
            None,
            EntityFlags::default(),
        );
        let fishing = |store: &EntityStore| store.snapshots(1.0)[0].fishing;
        assert!(!fishing(&store));
        spawn_object_at_origin(&mut store, 40, 90, 3);
        assert!(fishing(&store));
        store.destroy(&[40]);
        assert!(!fishing(&store));
    }
}
