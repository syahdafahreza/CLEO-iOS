//! Replaces the game's broken cheats system with our own system that integrates with the menu.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::{
    call_original, hook,
    meta::{
        gui,
        language::{self, Message, MessageKey},
        menu::{self, RowData, TabData},
        settings::{CheatTransience, Options},
    },
};
use lazy_static::lazy_static;
use log::error;
use once_cell::sync::Lazy;

#[derive(Copy, Clone)]
enum CheatTarget {
    Native(usize),
    Custom(fn()),
}

pub struct Cheat {
    id: usize,
    target: CheatTarget,
    code: &'static str,
    description: MessageKey,
}

lazy_static! {
    static ref WAITING_CHEATS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(vec![]);
}

impl Cheat {
    const fn new(index: usize, code: &'static str, description: MessageKey) -> Cheat {
        Cheat {
            id: index,
            target: CheatTarget::Native(index),
            code,
            description,
        }
    }

    const fn custom(id: usize, code: &'static str, description: MessageKey, handler: fn()) -> Cheat {
        Cheat {
            id,
            target: CheatTarget::Custom(handler),
            code,
            description,
        }
    }

    fn get_function(&self) -> Option<fn()> {
        match self.target {
            CheatTarget::Custom(handler) => Some(handler),
            CheatTarget::Native(native_index) => {
                // Full invincibility is managed directly by CLEO via update_invincibility so that
                // its active boolean status is preserved, displayed, and persistent.
                if self.description == MessageKey::CheatFullInvincibility {
                    return None;
                }

                #[cfg(target_pointer_width = "64")]
                let entry_address = 0x10065c358 + (native_index * 8);

                #[cfg(target_pointer_width = "32")]
                let entry_address = 0x004f6cf4 + (native_index * 4);

                let ptr = hook::slide::<*const usize>(entry_address);

                if ptr.is_null() {
                    None
                } else {
                    let raw_fn: usize = unsafe { *ptr };
                    if raw_fn == 0 {
                        None
                    } else {
                        let func: fn() = unsafe { std::mem::transmute(raw_fn) };
                        Some(func)
                    }
                }
            }
        }
    }

    fn is_active(&self) -> bool {
        match self.target {
            CheatTarget::Native(native_index) => unsafe {
                #[cfg(target_pointer_width = "64")]
                let base = 0x10072dda8;

                #[cfg(target_pointer_width = "32")]
                let base = 0x005bcde4;

                hook::slide::<*mut bool>(base + native_index)
                    .as_mut()
                    .map(|b| *b)
                    .unwrap_or(false)
            },
            CheatTarget::Custom(_) => false,
        }
    }

    fn queue(&self) {
        let mut waiting = WAITING_CHEATS.lock().unwrap();
        waiting.push(self.id);
    }

    fn cancel(&self) {
        let mut waiting = WAITING_CHEATS.lock().unwrap();
        waiting.retain(|cheat_index| *cheat_index != self.id);
    }

    fn is_in_queue(&self) -> bool {
        let waiting = WAITING_CHEATS.lock().unwrap();
        waiting.contains(&self.id)
    }

    fn run(&self) {
        if let Some(function) = self.get_function() {
            log::info!("Calling cheat function {:?} ({})", function, self.code);
            function();
            return;
        }

        // If the cheat has no function pointer, then we need to toggle its active status.
        if let CheatTarget::Native(native_index) = self.target {
            unsafe {
                #[cfg(target_pointer_width = "64")]
                let base = 0x10072dda8;

                #[cfg(target_pointer_width = "32")]
                let base = 0x005bcde4;

                if let Some(active) = hook::slide::<*mut bool>(base + native_index).as_mut() {
                    *active = !*active;
                }
            }
        }
    }
}

// (a, b) where a = "check b" and b = "save the cheat states". a is false when a save is in progress.
// This is a weak system for avoiding two saves happening at the same time, but it works well enough.
// Besides, it's practically impossible for a save to be triggered when one is already in progress because
//  saving is very fast.
static SAVE_FLAGS: Lazy<(AtomicBool, AtomicBool)> =
    Lazy::new(|| (AtomicBool::new(true), AtomicBool::new(false)));

// CCheat::DoCheats is where cheat codes are checked and then cheats activated (indirectly),
//  so we need to do our cheat stuff here to ensure that the cheats don't fuck up the game by
//  doing stuff at weird times. The point in CGame::Process where DoCheats is called is where
//  every other system in the game expects cheats to be activated.
// Cheats that need textures to be loaded - such as weapon or vehicle cheats - can crash the
//  game if they are executed on the wrong thread or at the wrong time, so it is very important
//  that we get this right.
fn is_invincible_cheat_active() -> bool {
    CHEATS.iter().any(|cheat| {
        (cheat.description == MessageKey::CheatNooneCanHurtMe
            || cheat.description == MessageKey::CheatFullInvincibility)
            && cheat.is_active()
    })
}

#[cfg(target_pointer_width = "32")]
fn update_invincibility(is_active: bool) {
    unsafe {
        // Native GTA SA v1.09 armv7 invincibility flag (at 0x0077716c in __DATA.__common).
        // Checked in CPed::InflictDamage (0x1ca524) to skip all incoming damage for the player.
        let native_invincible = hook::slide::<*mut bool>(0x0077716c);
        if !native_invincible.is_null() {
            *native_invincible = is_active;
        }

        if is_active {
            // FindPlayerPed(-1) at 0x0019d174 (Thumb-2 function)
            let find_player_ped = hook::slide_fn::<fn(i32) -> *mut u8>(0x0019d174);
            let player_ped = find_player_ped(-1);

            if !player_ped.is_null() {
                // CPed::m_fHealth is at offset 0x544
                let health_ptr = player_ped.add(0x544) as *mut f32;

                // Query player max health from CWorld::Players (0x0071c714 in __DATA.__common)
                let max_health = {
                    let players_ptr = hook::slide::<*const u8>(0x0071c714);
                    if !players_ptr.is_null() {
                        let max_h = *players_ptr.add(0x14f) as f32;
                        if max_h > 0.0 {
                            max_h
                        } else {
                            100.0
                        }
                    } else {
                        100.0
                    }
                };

                // Keep health topped up to max health so CJ never has low/depleted health
                if *health_ptr > 0.0 && *health_ptr < max_health {
                    *health_ptr = max_health;
                }
            }
        }
    }
}

#[cfg(target_pointer_width = "64")]
fn update_invincibility(_is_active: bool) {
    // 64-bit stub
}

fn do_cheats() {
    if let Ok(waiting) = WAITING_CHEATS.lock().as_mut() {
        // Perform all queued cheat actions.
        for cheat_index in waiting.iter() {
            if *cheat_index < CHEATS.len() {
                CHEATS[*cheat_index].run();
            }
        }

        // Clear the queue.
        waiting.clear();
    } else {
        error!("Unable to lock cheat queue for CCheat::DoCheats!");
    }

    // Keep invincibility state synchronized every game tick
    update_invincibility(is_invincible_cheat_active());

    if SAVE_FLAGS.0.load(Ordering::SeqCst) && SAVE_FLAGS.1.load(Ordering::SeqCst) {
        // Ignore further requests to save the cheat states.
        SAVE_FLAGS.0.store(false, Ordering::SeqCst);

        // We need to save the cheat states now. We only do this after the cheat functions have been called because
        //  some will clear their "enabled" status when they run.
        // todo: Check that saving cheats after execution is always a good idea.

        // We just save an array of bytes in the order of the cheats, with each being 1 or 0 depending on the status of that cheat.
        // We do this outside of our saving thread because we don't want the statuses to change while we're accessing them.
        let cheat_state_bytes: Vec<u8> = CHEATS
            .iter()
            .map(|cheat| {
                let is_active = cheat.is_active();
                if is_active {
                    log::info!("Saving status ON for cheat '{}'.", cheat.code);
                }
                is_active as u8
            })
            .collect();

        std::thread::spawn(|| {
            if let Err(err) = std::fs::write(
                crate::meta::resources::get_documents_path("cleo_saved_cheats.u8"),
                cheat_state_bytes,
            ) {
                log::error!("Error while saving cheat states: {}", err);
            } else {
                log::info!("Cheat states saved successfully.");
            }

            // Clear save request flag (so we don't keep saving infinitely).
            SAVE_FLAGS.1.store(false, Ordering::SeqCst);

            // Allow new saving requests to be processed.
            SAVE_FLAGS.0.store(true, Ordering::SeqCst);
        });
    }
}

struct CheatData {
    cheat: &'static Cheat,
    queued_state: Option<bool>,
}

impl CheatData {
    fn new(cheat: &'static Cheat) -> CheatData {
        CheatData {
            cheat,
            queued_state: if cheat.is_in_queue() {
                Some(!cheat.is_active())
            } else {
                None
            },
        }
    }

    fn will_be_active(&self) -> bool {
        self.queued_state.unwrap_or_else(|| self.cheat.is_active())
    }
}

impl RowData for CheatData {
    fn title(&self) -> Message {
        if self.cheat.code.is_empty() {
            MessageKey::CheatNoCodeTitle.to_message()
        } else {
            MessageKey::CheatCodeRowTitle
                .format(language::msg_args!["cheat_code" => self.cheat.code])
        }
    }

    fn detail(&self) -> menu::RowDetail {
        menu::RowDetail::Info(self.cheat.description.to_message())
    }

    fn value(&self) -> Message {
        /*
            State                       Tint        Status

            In queue, turning on        Blue        "Queued On"
            In queue, turning off       Red         "Queued Off"
            Not in queue, on            Green       "On"
            Not in queue, off           None        "Off"
        */

        let will_be_active = self.will_be_active();

        let key = if self.cheat.is_in_queue() {
            if will_be_active {
                MessageKey::CheatQueuedOn
            } else {
                MessageKey::CheatQueuedOff
            }
        } else if will_be_active {
            MessageKey::CheatOn
        } else {
            MessageKey::CheatOff
        };

        key.to_message()
    }

    fn tint(&self) -> Option<(u8, u8, u8)> {
        let will_be_active = self.will_be_active();

        if self.cheat.is_in_queue() {
            if will_be_active {
                Some(gui::colours::BLUE)
            } else {
                Some(gui::colours::RED)
            }
        } else if will_be_active {
            Some(gui::colours::GREEN)
        } else {
            None
        }
    }

    fn handle_tap(&mut self) -> bool {
        let is_queued = self.queued_state.is_some();

        if is_queued {
            // Remove the cheat from the queue.
            self.cheat.cancel();
            self.queued_state = None;
        } else {
            self.queued_state = Some(!self.cheat.is_active());

            // Not queued yet.
            self.cheat.queue();
        }

        if let CheatTransience::Persistent = Options::get().cheat_transience {
            // Request that the cheats be saved because it is likely that a status will change.
            SAVE_FLAGS.1.store(true, Ordering::SeqCst);
        }

        true
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CheatCategory {
    All,
    Weapons,
    HealthWanted,
    Vehicles,
    Traffic,
    Player,
    WeatherTime,
    Chaos,
    Misc,
}

impl CheatCategory {
    pub fn name(&self) -> &'static str {
        match self {
            CheatCategory::All => "SEMUA",
            CheatCategory::Weapons => "SENJATA",
            CheatCategory::HealthWanted => "KESEHATAN & POLISI",
            CheatCategory::Vehicles => "SPAWN KENDARAAN",
            CheatCategory::Traffic => "LALU LINTAS",
            CheatCategory::Player => "KARAKTER CJ",
            CheatCategory::WeatherTime => "CUACA & WAKTU",
            CheatCategory::Chaos => "KEKACAUAN (CHAOS)",
            CheatCategory::Misc => "LAIN-LAIN",
        }
    }

    pub fn next(&self) -> CheatCategory {
        match self {
            CheatCategory::All => CheatCategory::Weapons,
            CheatCategory::Weapons => CheatCategory::HealthWanted,
            CheatCategory::HealthWanted => CheatCategory::Vehicles,
            CheatCategory::Vehicles => CheatCategory::Traffic,
            CheatCategory::Traffic => CheatCategory::Player,
            CheatCategory::Player => CheatCategory::WeatherTime,
            CheatCategory::WeatherTime => CheatCategory::Chaos,
            CheatCategory::Chaos => CheatCategory::Misc,
            CheatCategory::Misc => CheatCategory::All,
        }
    }

    pub fn matches(&self, cat: CheatCategory) -> bool {
        match self {
            CheatCategory::All => true,
            _ => *self == cat,
        }
    }
}

lazy_static! {
    static ref CURRENT_CATEGORY: Mutex<CheatCategory> = Mutex::new(CheatCategory::All);
}

pub fn get_cheat_category(key: MessageKey) -> CheatCategory {
    match key {
        // Weapons
        MessageKey::CheatThugsArmoury
        | MessageKey::CheatProfessionalsKit
        | MessageKey::CheatNuttersToys
        | MessageKey::CheatWeapons4
        | MessageKey::CheatFullClip
        | MessageKey::CheatIWannaDriveby
        | MessageKey::CheatSlotMelee
        | MessageKey::CheatSlotHandgun
        | MessageKey::CheatSlotSmg
        | MessageKey::CheatSlotShotgun
        | MessageKey::CheatSlotAssaultRifle
        | MessageKey::CheatSlotLongRifle
        | MessageKey::CheatSlotThrown
        | MessageKey::CheatSlotHeavy
        | MessageKey::CheatSlotEquipment
        | MessageKey::CheatSlotOther => CheatCategory::Weapons,

        // Health & Wanted
        MessageKey::CheatINeedSomeHelp
        | MessageKey::CheatFullInvincibility
        | MessageKey::CheatNooneCanHurtMe
        | MessageKey::CheatTurnUpTheHeat
        | MessageKey::CheatTurnDownTheHeat
        | MessageKey::CheatIDoAsIPlease
        | MessageKey::CheatBringItOn => CheatCategory::HealthWanted,

        // Vehicles Spawner
        MessageKey::Cheat18Holes
        | MessageKey::CheatOldSpeedDemon
        | MessageKey::CheatTintedRancher
        | MessageKey::CheatNotForPublicRoads
        | MessageKey::CheatJustTryAndStopMe
        | MessageKey::CheatWheresTheFuneral
        | MessageKey::CheatCelebrityStatus
        | MessageKey::CheatTrueGrime
        | MessageKey::CheatJumpJet
        | MessageKey::CheatIWantToHover
        | MessageKey::CheatOhDude
        | MessageKey::CheatFourWheelFun
        | MessageKey::CheatHitTheRoadJack
        | MessageKey::CheatItsAllBull
        | MessageKey::CheatFlyingToStunt
        | MessageKey::CheatMonsterMash
        | MessageKey::CheatRocketman
        | MessageKey::CheatLetsGoBaseJumping
        | MessageKey::CheatPredator => CheatCategory::Vehicles,

        // Traffic & Vehicle physics
        MessageKey::CheatAllCarsGoBoom
        | MessageKey::CheatWheelsOnlyPlease
        | MessageKey::CheatStickLikeGlue
        | MessageKey::CheatDontTryAndStopMe
        | MessageKey::CheatAllDriversAreCriminals
        | MessageKey::CheatPinkIsTheNewCool
        | MessageKey::CheatSoLongAsItsBlack
        | MessageKey::CheatSidewaysWheels
        | MessageKey::CheatFlyingFish
        | MessageKey::CheatEveryoneIsPoor
        | MessageKey::CheatEveryoneIsRich
        | MessageKey::CheatChittyChittyBangBang
        | MessageKey::CheatCjPhoneHome
        | MessageKey::CheatTouchMyCarYouDie
        | MessageKey::CheatSpeedFreak
        | MessageKey::CheatBubbleCars
        | MessageKey::CheatGhostTown
        | MessageKey::CheatCoolTaxis => CheatCategory::Traffic,

        // Player & CJ stats
        MessageKey::CheatStingLikeABee
        | MessageKey::CheatIAmNeverHungry
        | MessageKey::CheatKangaroo
        | MessageKey::CheatManFromAtlantis
        | MessageKey::CheatWorshipMe
        | MessageKey::CheatHelloLadies
        | MessageKey::CheatWhoAteAllThePies
        | MessageKey::CheatBuffMeUp
        | MessageKey::CheatMaxGambling
        | MessageKey::CheatLeanAndMean
        | MessageKey::CheatICanGoAllNight
        | MessageKey::CheatProfessionalKiller
        | MessageKey::CheatNaturalTalent
        | MessageKey::CheatGoodbyeCruelWorld
        | MessageKey::CheatTakeAChillPill
        | MessageKey::CheatMaxDrivingSkill
        | MessageKey::CheatMinDrivingSkill
        | MessageKey::CheatMaxFlyingSkill
        | MessageKey::CheatMinFlyingSkill
        | MessageKey::CheatMaxBikeSkill
        | MessageKey::CheatMinBikeSkill
        | MessageKey::CheatMaxCyclingSkill
        | MessageKey::CheatMinCyclingSkill
        | MessageKey::CheatResetVehicleSkills
        | MessageKey::CheatMaxGfDenise
        | MessageKey::CheatMaxGfMichelle
        | MessageKey::CheatMaxGfHelena
        | MessageKey::CheatMaxGfBarbara
        | MessageKey::CheatMaxGfKatie
        | MessageKey::CheatMaxGfMillie
        | MessageKey::CheatMaxGfAll
        | MessageKey::CheatMinFat
        | MessageKey::CheatMinMuscle
        | MessageKey::CheatMaxHealthStat
        | MessageKey::CheatDefaultHealthStat
        | MessageKey::CheatMaxStamina
        | MessageKey::CheatMinStamina
        | MessageKey::CheatMaxLungCapacity
        | MessageKey::CheatMinLungCapacity
        | MessageKey::CheatResetWeaponSkills
        | MessageKey::CheatHitmanPistol
        | MessageKey::CheatHitmanShotgun
        | MessageKey::CheatHitmanMachineGun
        | MessageKey::CheatHitmanAssaultRifle => CheatCategory::Player,

        // Weather & Time
        MessageKey::CheatPleasantlyWarm
        | MessageKey::CheatTooDamnHot
        | MessageKey::CheatDullDullDay
        | MessageKey::CheatStayInAndWatchTv
        | MessageKey::CheatCantSeeWhereImGoing
        | MessageKey::CheatScottishSummer
        | MessageKey::CheatSandInMyEars
        | MessageKey::CheatClockForward
        | MessageKey::CheatTimeJustFliesBy
        | MessageKey::CheatSpeedItUp
        | MessageKey::CheatSlowItDown
        | MessageKey::CheatNightProwler
        | MessageKey::CheatDontBringOnTheNight => CheatCategory::WeatherTime,

        // Chaos & Riots
        MessageKey::CheatRoughNeighbourhood
        | MessageKey::CheatStopPickingOnMe
        | MessageKey::CheatSurroundedByNutters
        | MessageKey::CheatTimeToKickAss
        | MessageKey::CheatBlueSuedeShoes
        | MessageKey::CheatAttackOfTheVillagePeople
        | MessageKey::CheatLifesABeach
        | MessageKey::CheatOnlyHomiesAllowed
        | MessageKey::CheatBetterStayIndoors
        | MessageKey::CheatNinjaTown
        | MessageKey::CheatLoveConquersAll
        | MessageKey::CheatStateOfEmergency
        | MessageKey::CheatHicksville
        | MessageKey::CheatWannaBeInMyGang
        | MessageKey::CheatNooneCanStopUs
        | MessageKey::CheatRocketMayhem
        | MessageKey::CheatCrazyTown => CheatCategory::Chaos,

        // Misc
        MessageKey::CheatSkipMission
        | MessageKey::CheatProstitutesPay
        | MessageKey::CheatDebugMappings
        | MessageKey::CheatDebugTapToTarget
        | MessageKey::CheatDebugTargeting
        | MessageKey::CheatXboxHelper
        | MessageKey::CheatTeleportToMarker => CheatCategory::Misc,

        _ => CheatCategory::Misc,
    }
}

struct CategoryFilterRow {
    category: CheatCategory,
    count: usize,
}

impl RowData for CategoryFilterRow {
    fn title(&self) -> Message {
        MessageKey::CheatCodeRowTitle
            .format(language::msg_args!["cheat_code" => "[ KATEGORI CHEAT ]".to_string()])
    }

    fn detail(&self) -> menu::RowDetail {
        menu::RowDetail::Info(
            MessageKey::CheatCodeRowTitle.format(
                language::msg_args!["cheat_code" => "Ketuk untuk ganti filter kategori".to_string()],
            ),
        )
    }

    fn value(&self) -> Message {
        MessageKey::CheatCodeRowTitle.format(language::msg_args![
            "cheat_code" => format!("{} ({}) ▸", self.category.name(), self.count)
        ])
    }

    fn tint(&self) -> Option<(u8, u8, u8)> {
        Some(gui::colours::BLUE)
    }

    fn handle_tap(&mut self) -> bool {
        let mut cat = CURRENT_CATEGORY.lock().unwrap();
        *cat = cat.next();
        drop(cat);

        crate::meta::menu::MenuMessage::RebuildTab(2).send();
        false
    }
}

static ALL_SORTED_CHEATS: Lazy<Vec<&'static Cheat>> = Lazy::new(|| {
    let mut vec: Vec<&'static Cheat> = CHEATS.iter().collect();
    vec.sort_by_key(|cheat| {
        if cheat.code.is_empty() {
            "ZZZZZ"
        } else {
            cheat.code
        }
    });
    vec
});

pub fn tab_data() -> TabData {
    let current_cat = *CURRENT_CATEGORY.lock().unwrap();

    let filtered_cheats: Vec<&'static Cheat> = ALL_SORTED_CHEATS
        .iter()
        .copied()
        .filter(|cheat| current_cat.matches(get_cheat_category(cheat.description)))
        .collect();

    let count = filtered_cheats.len();

    let mut rows: Vec<Box<dyn RowData>> = Vec::with_capacity(count + 1);
    rows.push(Box::new(CategoryFilterRow {
        category: current_cat,
        count,
    }));

    for cheat in filtered_cheats {
        rows.push(Box::new(CheatData::new(cheat)));
    }

    TabData {
        name: MessageKey::CheatTabTitle.to_message(),
        warning: Some(MessageKey::CheatMenuWarning.to_message()),
        row_data: rows,
    }
}

fn reset_cheats() {
    log::info!("Resetting cheats");
    call_original!(crate::targets::reset_cheats);

    update_invincibility(false);

    if !matches!(Options::get().cheat_transience, CheatTransience::Persistent) {
        log::info!("Cheat saving/loading is disabled.");
        return;
    }

    log::info!("Loading saved cheats.");

    let path = crate::meta::resources::get_documents_path("cleo_saved_cheats.u8");

    if !path.exists() {
        log::info!("No saved cheats file found.");
        return;
    }

    match std::fs::read(path) {
        Ok(loaded_bytes) => {
            // Check that we have a file that matches our cheat count.
            if loaded_bytes.len() != CHEATS.len() {
                log::error!("Invalid cheat save: byte count must match cheat count.");
                return;
            }

            // Ensure that all the bytes are valid.
            for byte in &loaded_bytes {
                if byte != &0 && byte != &1 {
                    log::error!("Invalid cheat save: found non-Boolean byte.");
                    return;
                }
            }

            // Set all the cheat statuses according to the bytes in the file.
            for (i, b) in loaded_bytes.iter().enumerate() {
                if i < CHEATS.len() {
                    if let CheatTarget::Native(native_index) = CHEATS[i].target {
                        unsafe {
                            #[cfg(target_pointer_width = "64")]
                            let base = 0x10072dda8;

                            #[cfg(target_pointer_width = "32")]
                            let base = 0x005bcde4;

                            if let Some(ptr) = hook::slide::<*mut bool>(base + native_index).as_mut() {
                                *ptr = b == &1;
                            }
                        }
                    }
                }
            }

            log::info!("Cheats loaded successfully.");
            update_invincibility(is_invincible_cheat_active());
        }
        Err(err) => {
            log::error!("Error loading cheat file: {}", err);
        }
    }
}

pub fn init() {
    log::info!("installing cheat hooks...");
    crate::targets::do_cheats::install(do_cheats);
    crate::targets::reset_cheats::install(reset_cheats);
}

fn set_stat(stat_id: u16, val: f32) {
    #[cfg(target_pointer_width = "32")]
    unsafe {
        let set_stat_val = hook::slide_fn::<fn(u16, u32)>(0x001a5ec4);
        set_stat_val(stat_id, val.to_bits());
    }

    #[cfg(target_pointer_width = "64")]
    {
        let _ = (stat_id, val);
    }
}

fn rebuild_player() {
    #[cfg(target_pointer_width = "32")]
    unsafe {
        let find_player_ped = hook::slide_fn::<fn(i32) -> *mut u8>(0x0019d174);
        let player_ped = find_player_ped(-1);
        if !player_ped.is_null() {
            let rebuild = hook::slide_fn::<fn(*mut u8, i32)>(0x00215dac);
            rebuild(player_ped, 0);
        }
    }

    #[cfg(target_pointer_width = "64")]
    {}
}

fn set_girlfriend_stat(stat_id: u16, gf_index: usize, val: f32) {
    set_stat(stat_id, val);

    #[cfg(target_pointer_width = "32")]
    unsafe {
        let script_space = hook::slide::<*mut i32>(0x006a2914);
        if !script_space.is_null() {
            let var_ptr = script_space.add(1228 + gf_index);
            *var_ptr = val as i32;
        }
    }

    #[cfg(target_pointer_width = "64")]
    {
        let _ = gf_index;
    }
}

fn cheat_max_driving() {
    set_stat(160, 1000.0);
}

fn cheat_min_driving() {
    set_stat(160, 0.0);
}

fn cheat_max_flying() {
    set_stat(223, 1000.0);
}

fn cheat_min_flying() {
    set_stat(223, 0.0);
}

fn cheat_max_bike() {
    set_stat(229, 1000.0);
}

fn cheat_min_bike() {
    set_stat(229, 0.0);
}

fn cheat_max_cycling() {
    set_stat(230, 1000.0);
}

fn cheat_min_cycling() {
    set_stat(230, 0.0);
}

fn cheat_reset_vehicle_skills() {
    set_stat(160, 0.0);
    set_stat(223, 0.0);
    set_stat(229, 0.0);
    set_stat(230, 0.0);
}

fn cheat_gf_denise_max() {
    set_girlfriend_stat(252, 0, 100.0);
}

fn cheat_gf_michelle_max() {
    set_girlfriend_stat(253, 1, 100.0);
}

fn cheat_gf_helena_max() {
    set_girlfriend_stat(254, 2, 100.0);
}

fn cheat_gf_barbara_max() {
    set_girlfriend_stat(255, 3, 100.0);
}

fn cheat_gf_katie_max() {
    set_girlfriend_stat(256, 4, 100.0);
}

fn cheat_gf_millie_max() {
    set_girlfriend_stat(257, 5, 100.0);
}

fn cheat_gf_all_max() {
    set_girlfriend_stat(252, 0, 100.0);
    set_girlfriend_stat(253, 1, 100.0);
    set_girlfriend_stat(254, 2, 100.0);
    set_girlfriend_stat(255, 3, 100.0);
    set_girlfriend_stat(256, 4, 100.0);
    set_girlfriend_stat(257, 5, 100.0);
}

fn cheat_min_fat() {
    set_stat(21, 0.0);
    rebuild_player();
}

fn cheat_min_muscle() {
    set_stat(23, 0.0);
    rebuild_player();
}

fn cheat_max_health_stat() {
    set_stat(24, 1000.0);
    #[cfg(target_pointer_width = "32")]
    unsafe {
        let players_ptr = hook::slide::<*mut u8>(0x0071c714);
        if !players_ptr.is_null() {
            *players_ptr.add(0x14f) = 200;
        }
        let find_player_ped = hook::slide_fn::<fn(i32) -> *mut u8>(0x0019d174);
        let player_ped = find_player_ped(-1);
        if !player_ped.is_null() {
            let health_ptr = player_ped.add(0x544) as *mut f32;
            *health_ptr = 200.0;
        }
    }
}

fn cheat_default_health_stat() {
    set_stat(24, 569.0);
    #[cfg(target_pointer_width = "32")]
    unsafe {
        let players_ptr = hook::slide::<*mut u8>(0x0071c714);
        if !players_ptr.is_null() {
            *players_ptr.add(0x14f) = 100;
        }
        let find_player_ped = hook::slide_fn::<fn(i32) -> *mut u8>(0x0019d174);
        let player_ped = find_player_ped(-1);
        if !player_ped.is_null() {
            let health_ptr = player_ped.add(0x544) as *mut f32;
            if *health_ptr > 100.0 {
                *health_ptr = 100.0;
            }
        }
    }
}

fn cheat_max_stamina() {
    set_stat(22, 1000.0);
    set_stat(225, 1000.0);
}

fn cheat_min_stamina() {
    set_stat(22, 0.0);
    set_stat(225, 0.0);
}

fn cheat_max_lung_capacity() {
    set_stat(25, 1000.0);
}

fn cheat_min_lung_capacity() {
    set_stat(25, 0.0);
}

fn cheat_reset_weapon_skills() {
    for stat in 69..=79 {
        set_stat(stat, 0.0);
    }
}

fn cheat_hitman_pistol() {
    set_stat(69, 1000.0);
    set_stat(70, 1000.0);
    set_stat(71, 1000.0);
}

fn cheat_hitman_shotgun() {
    set_stat(72, 1000.0);
    set_stat(73, 1000.0);
    set_stat(74, 1000.0);
}

fn cheat_hitman_machine_gun() {
    set_stat(75, 1000.0);
    set_stat(76, 1000.0);
}

fn cheat_hitman_assault_rifle() {
    set_stat(77, 1000.0);
    set_stat(78, 1000.0);
    set_stat(79, 1000.0);
}

fn cheat_teleport_to_marker() {
    #[cfg(target_pointer_width = "32")]
    unsafe {
        // Read FrontEndMenuManager.m_nTargetBlipIndex (FrontEndMenuManager at 0x00774ddc, offset 0x48)
        let target_blip_ptr = hook::slide::<*const i32>(0x00774ddc + 0x48);
        if target_blip_ptr.is_null() {
            return;
        }
        let target_blip = *target_blip_ptr;
        if target_blip == 0 || target_blip == -1 {
            log::info!("Teleport to marker: no target marker set on map.");
            return;
        }

        let blip_index = (target_blip & 0xffff) as usize;
        let blip_counter = ((target_blip >> 16) & 0xffff) as u16;
        if blip_index >= 175 {
            log::warn!("Teleport to marker: invalid blip index {}", blip_index);
            return;
        }

        // CRadar::ms_RadarTrace at 0x00749fb0, each tRadarTrace is 0x28 (40) bytes
        let trace_ptr = hook::slide::<*const u8>(0x00749fb0 + blip_index * 0x28);
        if trace_ptr.is_null() {
            return;
        }

        let counter = *(trace_ptr.add(0x14) as *const u16);
        let flags = *trace_ptr.add(0x25);
        if counter != blip_counter || (flags & 0x2) == 0 {
            log::info!("Teleport to marker: marker blip is inactive.");
            return;
        }

        let x = *(trace_ptr.add(0x8) as *const f32);
        let y = *(trace_ptr.add(0xc) as *const f32);
        let z = *(trace_ptr.add(0x10) as *const f32);

        let find_player_ped = hook::slide_fn::<fn(i32) -> *mut u8>(0x0019d174);
        let player_ped = find_player_ped(-1);
        if player_ped.is_null() {
            return;
        }

        log::info!("Teleporting player to marker at ({}, {}, {})", x, y, z);

        // Select exterior (interior 0) and update area buildings (same as 04BB)
        let curr_area = hook::slide::<*mut i32>(0x0070bad8);
        if !curr_area.is_null() {
            *curr_area = 0;
        }
        hook::slide_fn::<fn()>(0x000ce580)();

        // Link player (and vehicle if driving) to interior 0 (same as 0860)
        *player_ped.add(0x33) = 0;
        *(player_ped.add(0x790) as *mut usize) = 0;
        let ped_flags = *(player_ped.add(0x484) as *const u32);
        if (ped_flags & 0x100) != 0 {
            let vehicle = *(player_ped.add(0x590) as *const *mut u8);
            if !vehicle.is_null() {
                *vehicle.add(0x33) = 0;
            }
        }

        // Load collision and scene at destination (same as 04E4 & 03CB)
        let dest = [x, y, z];
        hook::slide_fn::<fn(*const [f32; 3], i32)>(0x000d9acc)(&dest, 0);
        hook::slide_fn::<fn()>(0x001aeee8)();
        hook::slide_fn::<fn(*const [f32; 3])>(0x000cdf44)(&dest);
        hook::slide_fn::<fn()>(0x001aeb80)();

        // Put actor (and vehicle if driving) at (x, y, -100.0) so FindGroundZForCoord places them on ground (same as 00A1)
        let put_actor_at = hook::slide_fn::<fn(u32, *mut u8, u32, u32, f32, u32, u32)>(0x00121b70);
        put_actor_at(0, player_ped, x.to_bits(), y.to_bits(), -100.0, 1, 1);

        // Reset camera directly behind player (same as 0373)
        let camera = hook::slide::<*mut u8>(0x00705354);
        if !camera.is_null() {
            hook::slide_fn::<fn(*mut u8, i32)>(0x00172ffc)(camera, 0);
        }
    }
}

// We have to include the codes because the game doesn't have the array.
// Android does, though, so I copied the codes from there. The order has been preserved.
// The spreadsheet at
//   https://docs.google.com/spreadsheets/d/1-rmga12W9reALga7fct22tJ-1thxbbsfGiGltK2qgh0/edit?usp=sharing
//  was very helpful during research, and the page at https://gta.fandom.com/wiki/Cheats_in_GTA_San_Andreas
//  was really useful for writing cheat descriptions.
#[cfg(target_pointer_width = "32")]
static CHEATS: [Cheat; 139] = [
    Cheat::new(0, "THUGSARMOURY", MessageKey::CheatThugsArmoury),
    Cheat::new(1, "PROFESSIONALSKIT", MessageKey::CheatProfessionalsKit),
    Cheat::new(2, "NUTTERSTOYS", MessageKey::CheatNuttersToys),
    Cheat::new(3, "", MessageKey::CheatWeapons4),
    Cheat::new(4, "", MessageKey::CheatClockForward),
    Cheat::new(5, "", MessageKey::CheatSkipMission),
    Cheat::new(6, "", MessageKey::CheatFullInvincibility),
    Cheat::new(7, "", MessageKey::CheatDebugTapToTarget),
    Cheat::new(8, "", MessageKey::CheatDebugTargeting),
    Cheat::new(9, "INEEDSOMEHELP", MessageKey::CheatINeedSomeHelp),
    Cheat::new(10, "TURNUPTHEHEAT", MessageKey::CheatTurnUpTheHeat),
    Cheat::new(11, "TURNDOWNTHEHEAT", MessageKey::CheatTurnDownTheHeat),
    Cheat::new(12, "PLEASANTLYWARM", MessageKey::CheatPleasantlyWarm),
    Cheat::new(13, "TOODAMNHOT", MessageKey::CheatTooDamnHot),
    Cheat::new(14, "DULLDULLDAY", MessageKey::CheatDullDullDay),
    Cheat::new(15, "STAYINANDWATCHTV", MessageKey::CheatStayInAndWatchTv),
    Cheat::new(16, "CANTSEEWHEREIMGOING", MessageKey::CheatCantSeeWhereImGoing),
    Cheat::new(17, "TIMEJUSTFLIESBY", MessageKey::CheatTimeJustFliesBy),
    Cheat::new(18, "SPEEDITUP", MessageKey::CheatSpeedItUp),
    Cheat::new(19, "SLOWITDOWN", MessageKey::CheatSlowItDown),
    Cheat::new(20, "ROUGHNEIGHBOURHOOD", MessageKey::CheatRoughNeighbourhood),
    Cheat::new(21, "STOPPICKINGONME", MessageKey::CheatStopPickingOnMe),
    Cheat::new(22, "SURROUNDEDBYNUTTERS", MessageKey::CheatSurroundedByNutters),
    Cheat::new(23, "TIMETOKICKASS", MessageKey::CheatTimeToKickAss),
    Cheat::new(24, "OLDSPEEDDEMON", MessageKey::CheatOldSpeedDemon),
    Cheat::new(25, "", MessageKey::CheatTintedRancher),
    Cheat::new(26, "NOTFORPUBLICROADS", MessageKey::CheatNotForPublicRoads),
    Cheat::new(27, "JUSTTRYANDSTOPME", MessageKey::CheatJustTryAndStopMe),
    Cheat::new(28, "WHERESTHEFUNERAL", MessageKey::CheatWheresTheFuneral),
    Cheat::new(29, "CELEBRITYSTATUS", MessageKey::CheatCelebrityStatus),
    Cheat::new(30, "TRUEGRIME", MessageKey::CheatTrueGrime),
    Cheat::new(31, "18HOLES", MessageKey::Cheat18Holes),
    Cheat::new(32, "ALLCARSGOBOOM", MessageKey::CheatAllCarsGoBoom),
    Cheat::new(33, "WHEELSONLYPLEASE", MessageKey::CheatWheelsOnlyPlease),
    Cheat::new(34, "STICKLIKEGLUE", MessageKey::CheatStickLikeGlue),
    Cheat::new(35, "GOODBYECRUELWORLD", MessageKey::CheatGoodbyeCruelWorld),
    Cheat::new(36, "DONTTRYANDSTOPME", MessageKey::CheatDontTryAndStopMe),
    Cheat::new(37, "ALLDRIVERSARECRIMINALS", MessageKey::CheatAllDriversAreCriminals),
    Cheat::new(38, "PINKISTHENEWCOOL", MessageKey::CheatPinkIsTheNewCool),
    Cheat::new(39, "SOLONGASITSBLACK", MessageKey::CheatSoLongAsItsBlack),
    Cheat::new(40, "", MessageKey::CheatSidewaysWheels),
    Cheat::new(41, "FLYINGFISH", MessageKey::CheatFlyingFish),
    Cheat::new(42, "WHOATEALLTHEPIES", MessageKey::CheatWhoAteAllThePies),
    Cheat::new(43, "BUFFMEUP", MessageKey::CheatBuffMeUp),
    Cheat::new(44, "", MessageKey::CheatMaxGambling),
    Cheat::new(45, "LEANANDMEAN", MessageKey::CheatLeanAndMean),
    Cheat::new(46, "BLUESUEDESHOES", MessageKey::CheatBlueSuedeShoes),
    Cheat::new(47, "ATTACKOFTHEVILLAGEPEOPLE", MessageKey::CheatAttackOfTheVillagePeople),
    Cheat::new(48, "LIFESABEACH", MessageKey::CheatLifesABeach),
    Cheat::new(49, "ONLYHOMIESALLOWED", MessageKey::CheatOnlyHomiesAllowed),
    Cheat::new(50, "BETTERSTAYINDOORS", MessageKey::CheatBetterStayIndoors),
    Cheat::new(51, "NINJATOWN", MessageKey::CheatNinjaTown),
    Cheat::new(52, "LOVECONQUERSALL", MessageKey::CheatLoveConquersAll),
    Cheat::new(53, "EVERYONEISPOOR", MessageKey::CheatEveryoneIsPoor),
    Cheat::new(54, "EVERYONEISRICH", MessageKey::CheatEveryoneIsRich),
    Cheat::new(55, "CHITTYCHITTYBANGBANG", MessageKey::CheatChittyChittyBangBang),
    Cheat::new(56, "CJPHONEHOME", MessageKey::CheatCjPhoneHome),
    Cheat::new(57, "JUMPJET", MessageKey::CheatJumpJet),
    Cheat::new(58, "IWANTTOHOVER", MessageKey::CheatIWantToHover),
    Cheat::new(59, "TOUCHMYCARYOUDIE", MessageKey::CheatTouchMyCarYouDie),
    Cheat::new(60, "SPEEDFREAK", MessageKey::CheatSpeedFreak),
    Cheat::new(61, "BUBBLECARS", MessageKey::CheatBubbleCars),
    Cheat::new(62, "NIGHTPROWLER", MessageKey::CheatNightProwler),
    Cheat::new(63, "DONTBRINGONTHENIGHT", MessageKey::CheatDontBringOnTheNight),
    Cheat::new(64, "SCOTTISHSUMMER", MessageKey::CheatScottishSummer),
    Cheat::new(65, "SANDINMYEARS", MessageKey::CheatSandInMyEars),
    Cheat::new(66, "", MessageKey::CheatPredator),
    Cheat::new(67, "KANGAROO", MessageKey::CheatKangaroo),
    Cheat::new(68, "NOONECANHURTME", MessageKey::CheatNooneCanHurtMe),
    Cheat::new(69, "MANFROMATLANTIS", MessageKey::CheatManFromAtlantis),
    Cheat::new(70, "LETSGOBASEJUMPING", MessageKey::CheatLetsGoBaseJumping),
    Cheat::new(71, "ROCKETMAN", MessageKey::CheatRocketman),
    Cheat::new(72, "IDOASIPLEASE", MessageKey::CheatIDoAsIPlease),
    Cheat::new(73, "BRINGITON", MessageKey::CheatBringItOn),
    Cheat::new(74, "STINGLIKEABEE", MessageKey::CheatStingLikeABee),
    Cheat::new(75, "IAMNEVERHUNGRY", MessageKey::CheatIAmNeverHungry),
    Cheat::new(76, "STATEOFEMERGENCY", MessageKey::CheatStateOfEmergency),
    Cheat::new(77, "CRAZYTOWN", MessageKey::CheatCrazyTown),
    Cheat::new(78, "TAKEACHILLPILL", MessageKey::CheatTakeAChillPill),
    Cheat::new(79, "FULLCLIP", MessageKey::CheatFullClip),
    Cheat::new(80, "IWANNADRIVEBY", MessageKey::CheatIWannaDriveby),
    Cheat::new(81, "GHOSTTOWN", MessageKey::CheatGhostTown),
    Cheat::new(82, "HICKSVILLE", MessageKey::CheatHicksville),
    Cheat::new(83, "WANNABEINMYGANG", MessageKey::CheatWannaBeInMyGang),
    Cheat::new(84, "NOONECANSTOPUS", MessageKey::CheatNooneCanStopUs),
    Cheat::new(85, "ROCKETMAYHEM", MessageKey::CheatRocketMayhem),
    Cheat::new(86, "WORSHIPME", MessageKey::CheatWorshipMe),
    Cheat::new(87, "HELLOLADIES", MessageKey::CheatHelloLadies),
    Cheat::new(88, "ICANGOALLNIGHT", MessageKey::CheatICanGoAllNight),
    Cheat::new(89, "PROFESSIONALKILLER", MessageKey::CheatProfessionalKiller),
    Cheat::new(90, "NATURALTALENT", MessageKey::CheatNaturalTalent),
    Cheat::new(91, "OHDUDE", MessageKey::CheatOhDude),
    Cheat::new(92, "FOURWHEELFUN", MessageKey::CheatFourWheelFun),
    Cheat::new(93, "HITTHEROADJACK", MessageKey::CheatHitTheRoadJack),
    Cheat::new(94, "ITSALLBULL", MessageKey::CheatItsAllBull),
    Cheat::new(95, "FLYINGTOSTUNT", MessageKey::CheatFlyingToStunt),
    Cheat::new(96, "MONSTERMASH", MessageKey::CheatMonsterMash),
    Cheat::new(97, "", MessageKey::CheatProstitutesPay),
    Cheat::new(98, "", MessageKey::CheatCoolTaxis),
    Cheat::new(99, "", MessageKey::CheatSlotMelee),
    Cheat::new(100, "", MessageKey::CheatSlotHandgun),
    Cheat::new(101, "", MessageKey::CheatSlotSmg),
    Cheat::new(102, "", MessageKey::CheatSlotShotgun),
    Cheat::new(103, "", MessageKey::CheatSlotAssaultRifle),
    Cheat::new(104, "", MessageKey::CheatSlotLongRifle),
    Cheat::new(105, "", MessageKey::CheatSlotThrown),
    Cheat::new(106, "", MessageKey::CheatSlotHeavy),
    Cheat::new(107, "", MessageKey::CheatSlotEquipment),
    Cheat::new(108, "", MessageKey::CheatSlotOther),
    Cheat::custom(109, "MAXDRIVING", MessageKey::CheatMaxDrivingSkill, cheat_max_driving),
    Cheat::custom(110, "LOWDRIVING", MessageKey::CheatMinDrivingSkill, cheat_min_driving),
    Cheat::custom(111, "MAXFLYING", MessageKey::CheatMaxFlyingSkill, cheat_max_flying),
    Cheat::custom(112, "LOWFLYING", MessageKey::CheatMinFlyingSkill, cheat_min_flying),
    Cheat::custom(113, "MAXBIKESKILL", MessageKey::CheatMaxBikeSkill, cheat_max_bike),
    Cheat::custom(114, "LOWBIKESKILL", MessageKey::CheatMinBikeSkill, cheat_min_bike),
    Cheat::custom(115, "MAXCYCLING", MessageKey::CheatMaxCyclingSkill, cheat_max_cycling),
    Cheat::custom(116, "LOWCYCLING", MessageKey::CheatMinCyclingSkill, cheat_min_cycling),
    Cheat::custom(117, "RESETVEHSTATS", MessageKey::CheatResetVehicleSkills, cheat_reset_vehicle_skills),
    Cheat::custom(118, "GFDENISE", MessageKey::CheatMaxGfDenise, cheat_gf_denise_max),
    Cheat::custom(119, "GFMICHELLE", MessageKey::CheatMaxGfMichelle, cheat_gf_michelle_max),
    Cheat::custom(120, "GFHELENA", MessageKey::CheatMaxGfHelena, cheat_gf_helena_max),
    Cheat::custom(121, "GFBARBARA", MessageKey::CheatMaxGfBarbara, cheat_gf_barbara_max),
    Cheat::custom(122, "GFKATIE", MessageKey::CheatMaxGfKatie, cheat_gf_katie_max),
    Cheat::custom(123, "GFMILLIE", MessageKey::CheatMaxGfMillie, cheat_gf_millie_max),
    Cheat::custom(124, "GFALLMAX", MessageKey::CheatMaxGfAll, cheat_gf_all_max),
    Cheat::custom(125, "LOWFAT", MessageKey::CheatMinFat, cheat_min_fat),
    Cheat::custom(126, "LOWMUSCLE", MessageKey::CheatMinMuscle, cheat_min_muscle),
    Cheat::custom(127, "MAXHEALTHSTAT", MessageKey::CheatMaxHealthStat, cheat_max_health_stat),
    Cheat::custom(128, "DEFHEALTHSTAT", MessageKey::CheatDefaultHealthStat, cheat_default_health_stat),
    Cheat::custom(129, "MAXSTAMINA", MessageKey::CheatMaxStamina, cheat_max_stamina),
    Cheat::custom(130, "LOWSTAMINA", MessageKey::CheatMinStamina, cheat_min_stamina),
    Cheat::custom(131, "MAXLUNGCAP", MessageKey::CheatMaxLungCapacity, cheat_max_lung_capacity),
    Cheat::custom(132, "LOWLUNGCAP", MessageKey::CheatMinLungCapacity, cheat_min_lung_capacity),
    Cheat::custom(133, "LOWWEAPONSKILLS", MessageKey::CheatResetWeaponSkills, cheat_reset_weapon_skills),
    Cheat::custom(134, "HITMANPISTOL", MessageKey::CheatHitmanPistol, cheat_hitman_pistol),
    Cheat::custom(135, "HITMANSHOTGUN", MessageKey::CheatHitmanShotgun, cheat_hitman_shotgun),
    Cheat::custom(136, "HITMANMG", MessageKey::CheatHitmanMachineGun, cheat_hitman_machine_gun),
    Cheat::custom(137, "HITMANRIFLE", MessageKey::CheatHitmanAssaultRifle, cheat_hitman_assault_rifle),
    Cheat::custom(138, "TPMARKER", MessageKey::CheatTeleportToMarker, cheat_teleport_to_marker),
];

#[cfg(target_pointer_width = "64")]
static CHEATS: [Cheat; 141] = [
    Cheat::new(0, "THUGSARMOURY", MessageKey::CheatThugsArmoury),
    Cheat::new(1, "PROFESSIONALSKIT", MessageKey::CheatProfessionalsKit),
    Cheat::new(2, "NUTTERSTOYS", MessageKey::CheatNuttersToys),
    Cheat::new(3, "", MessageKey::CheatWeapons4),
    Cheat::new(4, "", MessageKey::CheatClockForward),
    Cheat::new(5, "", MessageKey::CheatSkipMission),
    Cheat::new(6, "", MessageKey::CheatDebugMappings),
    Cheat::new(7, "", MessageKey::CheatFullInvincibility),
    Cheat::new(8, "", MessageKey::CheatDebugTapToTarget),
    Cheat::new(9, "", MessageKey::CheatDebugTargeting),
    Cheat::new(10, "INEEDSOMEHELP", MessageKey::CheatINeedSomeHelp),
    Cheat::new(11, "TURNUPTHEHEAT", MessageKey::CheatTurnUpTheHeat),
    Cheat::new(12, "TURNDOWNTHEHEAT", MessageKey::CheatTurnDownTheHeat),
    Cheat::new(13, "PLEASANTLYWARM", MessageKey::CheatPleasantlyWarm),
    Cheat::new(14, "TOODAMNHOT", MessageKey::CheatTooDamnHot),
    Cheat::new(15, "DULLDULLDAY", MessageKey::CheatDullDullDay),
    Cheat::new(16, "STAYINANDWATCHTV", MessageKey::CheatStayInAndWatchTv),
    Cheat::new(
        17,
        "CANTSEEWHEREIMGOING",
        MessageKey::CheatCantSeeWhereImGoing,
    ),
    Cheat::new(18, "TIMEJUSTFLIESBY", MessageKey::CheatTimeJustFliesBy),
    Cheat::new(19, "SPEEDITUP", MessageKey::CheatSpeedItUp),
    Cheat::new(20, "SLOWITDOWN", MessageKey::CheatSlowItDown),
    Cheat::new(
        21,
        "ROUGHNEIGHBOURHOOD",
        MessageKey::CheatRoughNeighbourhood,
    ),
    Cheat::new(22, "STOPPICKINGONME", MessageKey::CheatStopPickingOnMe),
    Cheat::new(
        23,
        "SURROUNDEDBYNUTTERS",
        MessageKey::CheatSurroundedByNutters,
    ),
    Cheat::new(24, "TIMETOKICKASS", MessageKey::CheatTimeToKickAss),
    Cheat::new(25, "OLDSPEEDDEMON", MessageKey::CheatOldSpeedDemon),
    Cheat::new(26, "", MessageKey::CheatTintedRancher),
    Cheat::new(27, "NOTFORPUBLICROADS", MessageKey::CheatNotForPublicRoads),
    Cheat::new(28, "JUSTTRYANDSTOPME", MessageKey::CheatJustTryAndStopMe),
    Cheat::new(29, "WHERESTHEFUNERAL", MessageKey::CheatWheresTheFuneral),
    Cheat::new(30, "CELEBRITYSTATUS", MessageKey::CheatCelebrityStatus),
    Cheat::new(31, "TRUEGRIME", MessageKey::CheatTrueGrime),
    Cheat::new(32, "18HOLES", MessageKey::Cheat18Holes),
    Cheat::new(33, "ALLCARSGOBOOM", MessageKey::CheatAllCarsGoBoom),
    Cheat::new(34, "WHEELSONLYPLEASE", MessageKey::CheatWheelsOnlyPlease),
    Cheat::new(35, "STICKLIKEGLUE", MessageKey::CheatStickLikeGlue),
    Cheat::new(36, "GOODBYECRUELWORLD", MessageKey::CheatGoodbyeCruelWorld),
    Cheat::new(37, "DONTTRYANDSTOPME", MessageKey::CheatDontTryAndStopMe),
    Cheat::new(
        38,
        "ALLDRIVERSARECRIMINALS",
        MessageKey::CheatAllDriversAreCriminals,
    ),
    Cheat::new(39, "PINKISTHENEWCOOL", MessageKey::CheatPinkIsTheNewCool),
    Cheat::new(40, "SOLONGASITSBLACK", MessageKey::CheatSoLongAsItsBlack),
    Cheat::new(41, "", MessageKey::CheatSidewaysWheels),
    Cheat::new(42, "FLYINGFISH", MessageKey::CheatFlyingFish),
    Cheat::new(43, "WHOATEALLTHEPIES", MessageKey::CheatWhoAteAllThePies),
    Cheat::new(44, "BUFFMEUP", MessageKey::CheatBuffMeUp),
    Cheat::new(45, "", MessageKey::CheatMaxGambling),
    Cheat::new(46, "LEANANDMEAN", MessageKey::CheatLeanAndMean),
    Cheat::new(47, "BLUESUEDESHOES", MessageKey::CheatBlueSuedeShoes),
    Cheat::new(
        48,
        "ATTACKOFTHEVILLAGEPEOPLE",
        MessageKey::CheatAttackOfTheVillagePeople,
    ),
    Cheat::new(49, "LIFESABEACH", MessageKey::CheatLifesABeach),
    Cheat::new(50, "ONLYHOMIESALLOWED", MessageKey::CheatOnlyHomiesAllowed),
    Cheat::new(51, "BETTERSTAYINDOORS", MessageKey::CheatBetterStayIndoors),
    Cheat::new(52, "NINJATOWN", MessageKey::CheatNinjaTown),
    Cheat::new(53, "LOVECONQUERSALL", MessageKey::CheatLoveConquersAll),
    Cheat::new(54, "EVERYONEISPOOR", MessageKey::CheatEveryoneIsPoor),
    Cheat::new(55, "EVERYONEISRICH", MessageKey::CheatEveryoneIsRich),
    Cheat::new(
        56,
        "CHITTYCHITTYBANGBANG",
        MessageKey::CheatChittyChittyBangBang,
    ),
    Cheat::new(57, "CJPHONEHOME", MessageKey::CheatCjPhoneHome),
    Cheat::new(58, "JUMPJET", MessageKey::CheatJumpJet),
    Cheat::new(59, "IWANTTOHOVER", MessageKey::CheatIWantToHover),
    Cheat::new(60, "TOUCHMYCARYOUDIE", MessageKey::CheatTouchMyCarYouDie),
    Cheat::new(61, "SPEEDFREAK", MessageKey::CheatSpeedFreak),
    Cheat::new(62, "BUBBLECARS", MessageKey::CheatBubbleCars),
    Cheat::new(63, "NIGHTPROWLER", MessageKey::CheatNightProwler),
    Cheat::new(
        64,
        "DONTBRINGONTHENIGHT",
        MessageKey::CheatDontBringOnTheNight,
    ),
    Cheat::new(65, "SCOTTISHSUMMER", MessageKey::CheatScottishSummer),
    Cheat::new(66, "SANDINMYEARS", MessageKey::CheatSandInMyEars),
    Cheat::new(67, "", MessageKey::CheatPredator),
    Cheat::new(68, "KANGAROO", MessageKey::CheatKangaroo),
    Cheat::new(69, "NOONECANHURTME", MessageKey::CheatNooneCanHurtMe),
    Cheat::new(70, "MANFROMATLANTIS", MessageKey::CheatManFromAtlantis),
    Cheat::new(71, "LETSGOBASEJUMPING", MessageKey::CheatLetsGoBaseJumping),
    Cheat::new(72, "ROCKETMAN", MessageKey::CheatRocketman),
    Cheat::new(73, "IDOASIPLEASE", MessageKey::CheatIDoAsIPlease),
    Cheat::new(74, "BRINGITON", MessageKey::CheatBringItOn),
    Cheat::new(75, "STINGLIKEABEE", MessageKey::CheatStingLikeABee),
    Cheat::new(76, "IAMNEVERHUNGRY", MessageKey::CheatIAmNeverHungry),
    Cheat::new(77, "STATEOFEMERGENCY", MessageKey::CheatStateOfEmergency),
    Cheat::new(78, "CRAZYTOWN", MessageKey::CheatCrazyTown),
    Cheat::new(79, "TAKEACHILLPILL", MessageKey::CheatTakeAChillPill),
    Cheat::new(80, "FULLCLIP", MessageKey::CheatFullClip),
    Cheat::new(81, "IWANNADRIVEBY", MessageKey::CheatIWannaDriveby),
    Cheat::new(82, "GHOSTTOWN", MessageKey::CheatGhostTown),
    Cheat::new(83, "HICKSVILLE", MessageKey::CheatHicksville),
    Cheat::new(84, "WANNABEINMYGANG", MessageKey::CheatWannaBeInMyGang),
    Cheat::new(85, "NOONECANSTOPUS", MessageKey::CheatNooneCanStopUs),
    Cheat::new(86, "ROCKETMAYHEM", MessageKey::CheatRocketMayhem),
    Cheat::new(87, "WORSHIPME", MessageKey::CheatWorshipMe),
    Cheat::new(88, "HELLOLADIES", MessageKey::CheatHelloLadies),
    Cheat::new(89, "ICANGOALLNIGHT", MessageKey::CheatICanGoAllNight),
    Cheat::new(
        90,
        "PROFESSIONALKILLER",
        MessageKey::CheatProfessionalKiller,
    ),
    Cheat::new(91, "NATURALTALENT", MessageKey::CheatNaturalTalent),
    Cheat::new(92, "OHDUDE", MessageKey::CheatOhDude),
    Cheat::new(93, "FOURWHEELFUN", MessageKey::CheatFourWheelFun),
    Cheat::new(94, "HITTHEROADJACK", MessageKey::CheatHitTheRoadJack),
    Cheat::new(95, "ITSALLBULL", MessageKey::CheatItsAllBull),
    Cheat::new(96, "FLYINGTOSTUNT", MessageKey::CheatFlyingToStunt),
    Cheat::new(97, "MONSTERMASH", MessageKey::CheatMonsterMash),
    Cheat::new(98, "", MessageKey::CheatProstitutesPay),
    Cheat::new(99, "", MessageKey::CheatCoolTaxis),
    Cheat::new(100, "", MessageKey::CheatSlotMelee),
    Cheat::new(101, "", MessageKey::CheatSlotHandgun),
    Cheat::new(102, "", MessageKey::CheatSlotSmg),
    Cheat::new(103, "", MessageKey::CheatSlotShotgun),
    Cheat::new(104, "", MessageKey::CheatSlotAssaultRifle),
    Cheat::new(105, "", MessageKey::CheatSlotLongRifle),
    Cheat::new(106, "", MessageKey::CheatSlotThrown),
    Cheat::new(107, "", MessageKey::CheatSlotHeavy),
    Cheat::new(108, "", MessageKey::CheatSlotEquipment),
    Cheat::new(109, "", MessageKey::CheatSlotOther),
    Cheat::new(110, "", MessageKey::CheatXboxHelper),
    Cheat::custom(111, "MAXDRIVING", MessageKey::CheatMaxDrivingSkill, cheat_max_driving),
    Cheat::custom(112, "LOWDRIVING", MessageKey::CheatMinDrivingSkill, cheat_min_driving),
    Cheat::custom(113, "MAXFLYING", MessageKey::CheatMaxFlyingSkill, cheat_max_flying),
    Cheat::custom(114, "LOWFLYING", MessageKey::CheatMinFlyingSkill, cheat_min_flying),
    Cheat::custom(115, "MAXBIKESKILL", MessageKey::CheatMaxBikeSkill, cheat_max_bike),
    Cheat::custom(116, "LOWBIKESKILL", MessageKey::CheatMinBikeSkill, cheat_min_bike),
    Cheat::custom(117, "MAXCYCLING", MessageKey::CheatMaxCyclingSkill, cheat_max_cycling),
    Cheat::custom(118, "LOWCYCLING", MessageKey::CheatMinCyclingSkill, cheat_min_cycling),
    Cheat::custom(119, "RESETVEHSTATS", MessageKey::CheatResetVehicleSkills, cheat_reset_vehicle_skills),
    Cheat::custom(120, "GFDENISE", MessageKey::CheatMaxGfDenise, cheat_gf_denise_max),
    Cheat::custom(121, "GFMICHELLE", MessageKey::CheatMaxGfMichelle, cheat_gf_michelle_max),
    Cheat::custom(122, "GFHELENA", MessageKey::CheatMaxGfHelena, cheat_gf_helena_max),
    Cheat::custom(123, "GFBARBARA", MessageKey::CheatMaxGfBarbara, cheat_gf_barbara_max),
    Cheat::custom(124, "GFKATIE", MessageKey::CheatMaxGfKatie, cheat_gf_katie_max),
    Cheat::custom(125, "GFMILLIE", MessageKey::CheatMaxGfMillie, cheat_gf_millie_max),
    Cheat::custom(126, "GFALLMAX", MessageKey::CheatMaxGfAll, cheat_gf_all_max),
    Cheat::custom(127, "LOWFAT", MessageKey::CheatMinFat, cheat_min_fat),
    Cheat::custom(128, "LOWMUSCLE", MessageKey::CheatMinMuscle, cheat_min_muscle),
    Cheat::custom(129, "MAXHEALTHSTAT", MessageKey::CheatMaxHealthStat, cheat_max_health_stat),
    Cheat::custom(130, "DEFHEALTHSTAT", MessageKey::CheatDefaultHealthStat, cheat_default_health_stat),
    Cheat::custom(131, "MAXSTAMINA", MessageKey::CheatMaxStamina, cheat_max_stamina),
    Cheat::custom(132, "LOWSTAMINA", MessageKey::CheatMinStamina, cheat_min_stamina),
    Cheat::custom(133, "MAXLUNGCAP", MessageKey::CheatMaxLungCapacity, cheat_max_lung_capacity),
    Cheat::custom(134, "LOWLUNGCAP", MessageKey::CheatMinLungCapacity, cheat_min_lung_capacity),
    Cheat::custom(135, "LOWWEAPONSKILLS", MessageKey::CheatResetWeaponSkills, cheat_reset_weapon_skills),
    Cheat::custom(136, "HITMANPISTOL", MessageKey::CheatHitmanPistol, cheat_hitman_pistol),
    Cheat::custom(137, "HITMANSHOTGUN", MessageKey::CheatHitmanShotgun, cheat_hitman_shotgun),
    Cheat::custom(138, "HITMANMG", MessageKey::CheatHitmanMachineGun, cheat_hitman_machine_gun),
    Cheat::custom(139, "HITMANRIFLE", MessageKey::CheatHitmanAssaultRifle, cheat_hitman_assault_rifle),
    Cheat::custom(140, "TPMARKER", MessageKey::CheatTeleportToMarker, cheat_teleport_to_marker),
];
