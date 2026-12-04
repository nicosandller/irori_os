//! What is read from each kind of object, and how its bytes become numbers.
//!
//! Written from the ECHONET Lite device object specifications (Appendix, release Q and later):
//! the electric water heater (`0x026B`), household solar power generation (`0x0279`) and power
//! distribution board metering (`0x0287`), and the power and energy any object may carry
//! (`0x84`, `0x85`). A property is only ever asked for when the object lists it in its Get map.
//!
//! A value outside its property's range is unknown, never a number: the specification reserves
//! the top codes of each size for "no data", overflow and underflow.

use irori_types::{BinarySensorClass, EntityCategory, SensorClass, StateClass};

use crate::frame::epc;

/// A value read from a property.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Number(f64),
    On(bool),
}

/// What some values need from another property of the same object, read once.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Context {
    /// A distribution board's unit for its energy totals (`0xC2`), as a power of ten of kWh.
    pub energy_exponent: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Sensor {
        class: Option<SensorClass>,
        unit: &'static str,
        state_class: StateClass,
        category: Option<EntityCategory>,
    },
    Binary {
        class: Option<BinarySensorClass>,
    },
}

/// One reading of an object: a property, or one part of it.
#[derive(Debug, Clone, Copy)]
pub struct Reading {
    pub epc: u8,
    /// The end of the entity's unique id.
    pub suffix: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub decode: fn(&[u8], &Context) -> Option<Value>,
}

/// A kind of object this extension describes.
#[derive(Debug)]
pub struct Class {
    pub code: u16,
    /// The device's name, before its model.
    pub name: &'static str,
    pub readings: &'static [Reading],
    /// Read once when the object is set up, for its [`Context`].
    pub setup: &'static [u8],
}

pub const WATER_HEATER: u16 = 0x026B;
pub const SOLAR: u16 = 0x0279;
pub const DISTRIBUTION_BOARD: u16 = 0x0287;

/// A water heater's properties its own entity is made of.
pub mod heater {
    /// Automatic water heating setting: `0x41` auto, `0x42` manual heating, `0x43` manual no
    /// heating.
    pub const HEATING: u8 = 0xB0;
    /// Water heating temperature setting, °C, `0xFD` undefined.
    pub const TARGET: u8 = 0xB3;
    /// Measured temperature of the water in the tank, °C.
    pub const WATER: u8 = 0xC1;
}

/// The distribution board's unit for its energy totals.
pub const BOARD_ENERGY_UNIT: u8 = 0xC2;

const fn sensor(
    class: SensorClass,
    unit: &'static str,
    state_class: StateClass,
    category: Option<EntityCategory>,
) -> Kind {
    Kind::Sensor {
        class: Some(class),
        unit,
        state_class,
        category,
    }
}

const POWER: Kind = sensor(SensorClass::Power, "W", StateClass::Measurement, None);
const ENERGY: Kind = sensor(
    SensorClass::Energy,
    "kWh",
    StateClass::TotalIncreasing,
    None,
);

/// What any object may carry: its own power draw and energy use.
pub const COMMON: &[Reading] = &[
    Reading {
        epc: epc::POWER,
        suffix: "power",
        name: "Power",
        kind: POWER,
        decode: watts_u16,
    },
    Reading {
        epc: epc::ENERGY,
        suffix: "energy",
        name: "Energy",
        kind: ENERGY,
        decode: kwh_milli,
    },
];

pub static CLASSES: &[Class] = &[
    Class {
        code: WATER_HEATER,
        name: "Electric water heater",
        readings: &[
            Reading {
                epc: heater::WATER,
                suffix: "water_temperature",
                name: "Water temperature",
                kind: sensor(
                    SensorClass::Temperature,
                    "°C",
                    StateClass::Measurement,
                    None,
                ),
                decode: celsius_u8,
            },
            Reading {
                epc: 0xE1,
                suffix: "hot_water_remaining",
                name: "Hot water remaining",
                kind: sensor(
                    SensorClass::VolumeStorage,
                    "L",
                    StateClass::Measurement,
                    None,
                ),
                decode: litres_u16,
            },
            Reading {
                epc: 0xE2,
                suffix: "tank_capacity",
                name: "Tank capacity",
                kind: sensor(
                    SensorClass::VolumeStorage,
                    "L",
                    StateClass::Measurement,
                    Some(EntityCategory::Diagnostic),
                ),
                decode: litres_u16,
            },
            Reading {
                epc: 0xB2,
                suffix: "heating",
                name: "Heating",
                kind: Kind::Binary {
                    class: Some(BinarySensorClass::Heat),
                },
                decode: yes_no,
            },
            Reading {
                epc: 0xC3,
                suffix: "supplying_hot_water",
                name: "Supplying hot water",
                kind: Kind::Binary {
                    class: Some(BinarySensorClass::Running),
                },
                decode: yes_no,
            },
        ],
        setup: &[],
    },
    Class {
        code: SOLAR,
        name: "Solar power",
        readings: &[
            Reading {
                epc: 0xE0,
                suffix: "generating",
                name: "Generating",
                kind: POWER,
                decode: watts_u16,
            },
            Reading {
                epc: 0xE1,
                suffix: "energy_generated",
                name: "Energy generated",
                kind: ENERGY,
                decode: kwh_milli,
            },
            Reading {
                epc: 0xE3,
                suffix: "energy_sold",
                name: "Energy sold",
                kind: ENERGY,
                decode: kwh_milli,
            },
        ],
        setup: &[],
    },
    Class {
        code: DISTRIBUTION_BOARD,
        name: "Distribution board",
        readings: &[
            // "Normal direction" is energy coming in from the grid, "reverse" going out to it.
            Reading {
                epc: 0xC0,
                suffix: "energy_from_grid",
                name: "Energy from the grid",
                kind: ENERGY,
                decode: board_kwh,
            },
            Reading {
                epc: 0xC1,
                suffix: "energy_to_grid",
                name: "Energy to the grid",
                kind: ENERGY,
                decode: board_kwh,
            },
            // Positive while the home draws from the grid, negative while it sends power out.
            Reading {
                epc: 0xC6,
                suffix: "grid_power",
                name: "Grid power",
                kind: POWER,
                decode: watts_i32,
            },
            Reading {
                epc: 0xC7,
                suffix: "current_r",
                name: "Current, R phase",
                kind: sensor(SensorClass::Current, "A", StateClass::Measurement, None),
                decode: |edt, _| deci_i16(edt.get(0..2)?),
            },
            Reading {
                epc: 0xC7,
                suffix: "current_t",
                name: "Current, T phase",
                kind: sensor(SensorClass::Current, "A", StateClass::Measurement, None),
                decode: |edt, _| deci_i16(edt.get(2..4)?),
            },
            Reading {
                epc: 0xC8,
                suffix: "voltage_r_n",
                name: "Voltage, R to N",
                kind: sensor(SensorClass::Voltage, "V", StateClass::Measurement, None),
                decode: |edt, _| deci_u16(edt.get(0..2)?),
            },
            Reading {
                epc: 0xC8,
                suffix: "voltage_n_t",
                name: "Voltage, N to T",
                kind: sensor(SensorClass::Voltage, "V", StateClass::Measurement, None),
                decode: |edt, _| deci_u16(edt.get(2..4)?),
            },
        ],
        setup: &[BOARD_ENERGY_UNIT],
    },
];

pub fn class(code: u16) -> Option<&'static Class> {
    CLASSES.iter().find(|class| class.code == code)
}

/// The name of an object this extension has no table for, when it still meters itself.
pub fn other_name(code: u16) -> String {
    format!("ECHONET Lite device {code:04X}")
}

/// Objects never described, though they may meter: what the node is, and controllers.
pub fn is_skipped(code: u16) -> bool {
    matches!(code, 0x0EF0 | 0x05FF)
}

fn exactly<const N: usize>(edt: &[u8]) -> Option<[u8; N]> {
    edt.try_into().ok()
}

fn celsius_u8(edt: &[u8], _: &Context) -> Option<Value> {
    let [value] = exactly::<1>(edt)?;
    (value <= 100).then_some(Value::Number(f64::from(value)))
}

/// A water heater's target, which is also read for its entity.
pub fn target_celsius(edt: &[u8]) -> Option<f64> {
    match celsius_u8(edt, &Context::default())? {
        Value::Number(value) => Some(value),
        Value::On(_) => None,
    }
}

fn u16_up_to_65533(edt: &[u8]) -> Option<f64> {
    let value = u16::from_be_bytes(exactly::<2>(edt)?);
    (value <= 65533).then_some(f64::from(value))
}

fn watts_u16(edt: &[u8], _: &Context) -> Option<Value> {
    u16_up_to_65533(edt).map(Value::Number)
}

fn litres_u16(edt: &[u8], _: &Context) -> Option<Value> {
    u16_up_to_65533(edt).map(Value::Number)
}

/// Thousandths of a kWh in four bytes, 0 to 999,999.999 kWh.
fn kwh_milli(edt: &[u8], _: &Context) -> Option<Value> {
    let value = u32::from_be_bytes(exactly::<4>(edt)?);
    (value <= 999_999_999).then(|| Value::Number(f64::from(value) / 1000.0))
}

/// A board's energy total, in the unit its `0xC2` says (1 kWh when it says none). 0 to
/// 99,999,999 of that unit; `FFFFFFFE` is no data.
fn board_kwh(edt: &[u8], context: &Context) -> Option<Value> {
    let value = u32::from_be_bytes(exactly::<4>(edt)?);
    if value > 99_999_999 {
        return None;
    }
    let exponent = context.energy_exponent.unwrap_or(0);
    let value = f64::from(value);
    // Divided rather than multiplied by a fraction, so 13723949 × 0.001 reads 13723.949.
    Some(Value::Number(if exponent < 0 {
        value / 10f64.powi(-exponent)
    } else {
        value * 10f64.powi(exponent)
    }))
}

/// `0xC2`: the board's energy unit, as a power of ten of kWh.
pub fn energy_exponent(edt: &[u8]) -> Option<i32> {
    match exactly::<1>(edt)? {
        [0x00] => Some(0),
        [0x01] => Some(-1),
        [0x02] => Some(-2),
        [0x03] => Some(-3),
        [0x04] => Some(-4),
        [0x0A] => Some(1),
        [0x0B] => Some(2),
        [0x0C] => Some(3),
        [0x0D] => Some(4),
        _ => None,
    }
}

/// Signed watts in four bytes. `7FFFFFFE` is no data; `7FFFFFFF` and `80000000` are overflow and
/// underflow.
fn watts_i32(edt: &[u8], _: &Context) -> Option<Value> {
    let value = i32::from_be_bytes(exactly::<4>(edt)?);
    (-2_147_483_647..=2_147_483_645)
        .contains(&value)
        .then(|| Value::Number(f64::from(value)))
}

/// Tenths, signed, in two bytes. `7FFE` is no data.
fn deci_i16(edt: &[u8]) -> Option<Value> {
    let value = i16::from_be_bytes(exactly::<2>(edt)?);
    (-32767..=32765)
        .contains(&value)
        .then(|| Value::Number(f64::from(value) / 10.0))
}

/// Tenths, unsigned, in two bytes.
fn deci_u16(edt: &[u8]) -> Option<Value> {
    u16_up_to_65533(edt).map(|value| Value::Number(value / 10.0))
}

/// `0x41` yes, `0x42` no.
fn yes_no(edt: &[u8], _: &Context) -> Option<Value> {
    match exactly::<1>(edt)? {
        [0x41] => Some(Value::On(true)),
        [0x42] => Some(Value::On(false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(class: u16, suffix: &str, edt: &[u8], context: &Context) -> Option<Value> {
        let reading = super::class(class)
            .map(|class| class.readings)
            .unwrap_or(COMMON)
            .iter()
            .chain(COMMON)
            .find(|reading| reading.suffix == suffix)
            .expect("a reading");
        (reading.decode)(edt, context)
    }

    const NONE: Context = Context {
        energy_exponent: None,
    };

    #[test]
    fn solar_power_and_energy() {
        assert_eq!(
            read(SOLAR, "generating", &[0x0B, 0xB8], &NONE),
            Some(Value::Number(3000.0))
        );
        assert_eq!(read(SOLAR, "generating", &[0xFF, 0xFE], &NONE), None);
        // 5,298.548 kWh in thousandths.
        assert_eq!(
            read(
                SOLAR,
                "energy_generated",
                &5_298_548u32.to_be_bytes(),
                &NONE
            ),
            Some(Value::Number(5298.548))
        );
        assert_eq!(
            read(SOLAR, "energy_sold", &[0xFF, 0xFF, 0xFF, 0xFE], &NONE),
            None
        );
        assert_eq!(read(SOLAR, "energy_sold", &[0x00, 0x01], &NONE), None);
    }

    #[test]
    fn a_board_counts_energy_in_its_own_unit() {
        let thousandths = Context {
            energy_exponent: energy_exponent(&[0x03]),
        };
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "energy_from_grid",
                &13_723_949u32.to_be_bytes(),
                &thousandths
            ),
            Some(Value::Number(13723.949))
        );
        let tens = Context {
            energy_exponent: energy_exponent(&[0x0A]),
        };
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "energy_to_grid",
                &507u32.to_be_bytes(),
                &tens
            ),
            Some(Value::Number(5070.0))
        );
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "energy_to_grid",
                &[0xFF, 0xFF, 0xFF, 0xFE],
                &tens
            ),
            None,
            "no data"
        );
        assert_eq!(energy_exponent(&[0x05]), None);
    }

    #[test]
    fn a_board_reads_signed_power_and_both_phases() {
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "grid_power",
                &3995i32.to_be_bytes(),
                &NONE
            ),
            Some(Value::Number(3995.0))
        );
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "grid_power",
                &(-1200i32).to_be_bytes(),
                &NONE
            ),
            Some(Value::Number(-1200.0)),
            "sending power out"
        );
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "grid_power",
                &0x7FFF_FFFEi32.to_be_bytes(),
                &NONE
            ),
            None
        );
        // R 21.0 A, T -18.7 A.
        let currents = [0x00, 0xD2, 0xFF, 0x45];
        assert_eq!(
            read(DISTRIBUTION_BOARD, "current_r", &currents, &NONE),
            Some(Value::Number(21.0))
        );
        assert_eq!(
            read(DISTRIBUTION_BOARD, "current_t", &currents, &NONE),
            Some(Value::Number(-18.7))
        );
        assert_eq!(
            read(
                DISTRIBUTION_BOARD,
                "current_t",
                &[0x00, 0xD2, 0x7F, 0xFE],
                &NONE
            ),
            None
        );
        // 100.5 V and 101.8 V.
        let voltages = [0x03, 0xED, 0x03, 0xFA];
        assert_eq!(
            read(DISTRIBUTION_BOARD, "voltage_r_n", &voltages, &NONE),
            Some(Value::Number(100.5))
        );
        assert_eq!(
            read(DISTRIBUTION_BOARD, "voltage_n_t", &voltages, &NONE),
            Some(Value::Number(101.8))
        );
        assert_eq!(
            read(DISTRIBUTION_BOARD, "voltage_n_t", &voltages[..3], &NONE),
            None
        );
    }

    #[test]
    fn a_water_heater_reads_its_tank() {
        assert_eq!(
            read(WATER_HEATER, "water_temperature", &[71], &NONE),
            Some(Value::Number(71.0))
        );
        assert_eq!(
            read(WATER_HEATER, "water_temperature", &[0xFD], &NONE),
            None
        );
        assert_eq!(
            read(WATER_HEATER, "hot_water_remaining", &[0x01, 0x22], &NONE),
            Some(Value::Number(290.0))
        );
        assert_eq!(
            read(WATER_HEATER, "heating", &[0x41], &NONE),
            Some(Value::On(true))
        );
        assert_eq!(
            read(WATER_HEATER, "heating", &[0x42], &NONE),
            Some(Value::On(false))
        );
        assert_eq!(read(WATER_HEATER, "heating", &[0x30], &NONE), None);
        assert_eq!(
            read(WATER_HEATER, "energy", &2_645_088u32.to_be_bytes(), &NONE),
            Some(Value::Number(2645.088))
        );
        assert_eq!(target_celsius(&[80]), Some(80.0));
        assert_eq!(target_celsius(&[0xFD]), None, "undefined");
    }

    #[test]
    fn every_reading_of_a_class_has_its_own_id() {
        for class in CLASSES {
            let mut suffixes: Vec<&str> = class
                .readings
                .iter()
                .chain(COMMON)
                .map(|reading| reading.suffix)
                .collect();
            suffixes.push("water_heater");
            let all = suffixes.len();
            suffixes.sort_unstable();
            suffixes.dedup();
            assert_eq!(suffixes.len(), all, "{}", class.name);
        }
    }
}
