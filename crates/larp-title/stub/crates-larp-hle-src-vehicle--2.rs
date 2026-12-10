// The layout as in the real file; the globals and the weapon hash are
// neutral without the title data.
const ENTITY_TYPE_VEHICLE: u8 = 2;
const ENTITY_TYPE_PED: u8 = 3;
const INVALID_HANDLE_IDX: u32 = 0x0001_ffff;
/// The vehicle's model info (`[veh + 0x20]`): `(u8 [+0x99] & 7) == 5` is a
/// vehicle's; `u32 [+0x1dc]` its type (1 plane, 5 helicopter, 6 blimp).
const MODEL_TYPE_MASK: u8 = 0x07;
const MODEL_TYPE_VEHICLE: u8 = 5;
const VEH_MODEL_TYPE_OFF: u64 = 0x1dc;
const VEH_TYPE_AIRCRAFT_MASK: u32 = 0x62;
/// The peds' component table: stride (u32), map (*u16), pools.
const PED_COMP_STRIDE: usize = 0;
const PED_COMP_MAP: usize = 0;
const PED_COMP_POOLS: usize = 0;
const PED_COMP_VEH_ALT: usize = 0x46;
const PED_COMP_VEHICLE: usize = 0x47;
/// The ped's equipped weapon component (`0x4b`): its hash is at `+0x1714`,
/// `WEAPON_UNARMED` for empty hands (larpcity `vehicle.rs`, `is_unarmed`).
const PED_COMP_WEAPON: usize = 0x4b;
const PED_WEAPON_HASH_OFF: u64 = 0x1714;
const WEAPON_UNARMED_HASH: u32 = 0xa271_9263;
const PED_IN_VEHICLE_BIT: u32 = 0x20;
/// The ped pool, and the entity pools' ped entry.
const PED_POOL: usize = 0;
const ENTITY_POOL_PED: usize = 0;
/// The per-entity-type component registry; `+0x77` the seat component's slot.
const GLOBAL_COMP_REGISTRY: usize = 0;
const GLOBAL_COMP_REG_STRIDE: usize = 0x238;
const VEH_SEAT_COMP_SLOT_OFF: usize = 0x77;
