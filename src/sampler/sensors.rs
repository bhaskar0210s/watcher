use alloc::string::String;
use alloc::vec::Vec;

use super::smc::{Smc, fourcc};
use crate::sys::os::sysctl;
use crate::ui::format::push_int;

// SMC temperature keys per Apple Silicon generation, taken from Stats
// (github.com/exelban/stats, Modules/Sensors/values.swift, MIT licensed).
type Keys = &'static [&'static [u8; 4]];

const NONE: Keys = &[];

const M1_CPU: Keys = &[b"Tp09", b"Tp0T", b"Tp01", b"Tp05", b"Tp0D", b"Tp0H", b"Tp0L", b"Tp0P", b"Tp0X", b"Tp0b"];
const M1_GPU: Keys = &[b"Tg05", b"Tg0D", b"Tg0L", b"Tg0T"];
const M1_MEMORY: Keys = &[b"Tm02", b"Tm06", b"Tm08", b"Tm09"];

const M2_CPU: Keys =
    &[b"Tp1h", b"Tp1t", b"Tp1p", b"Tp1l", b"Tp01", b"Tp05", b"Tp09", b"Tp0D", b"Tp0X", b"Tp0b", b"Tp0f", b"Tp0j"];
const M2_GPU: Keys = &[b"Tg0f", b"Tg0j"];

const M3_CPU: Keys = &[
    b"Te05", b"Te0L", b"Te0P", b"Te0S", b"Tf04", b"Tf09", b"Tf0A", b"Tf0B", b"Tf0D", b"Tf0E", b"Tf44", b"Tf49", b"Tf4A",
    b"Tf4B", b"Tf4D", b"Tf4E",
];
const M3_GPU: Keys = &[b"Tf14", b"Tf18", b"Tf19", b"Tf1A", b"Tf24", b"Tf28", b"Tf29", b"Tf2A"];

const M4_CPU: Keys =
    &[b"Te05", b"Te0S", b"Te09", b"Te0H", b"Tp01", b"Tp05", b"Tp09", b"Tp0D", b"Tp0V", b"Tp0Y", b"Tp0b", b"Tp0e"];
const M4_GPU: Keys = &[b"Tg0G", b"Tg0H", b"Tg0K", b"Tg0L", b"Tg0d", b"Tg0e", b"Tg0j", b"Tg0k"];
const M4_PRO_GPU: Keys = &[b"Tg1U", b"Tg1k", b"Tg0K", b"Tg0L", b"Tg0d", b"Tg0e", b"Tg0j", b"Tg0k"];
const M4_MEMORY: Keys = &[b"Tm0p", b"Tm1p", b"Tm2p"];

const M5_CPU: Keys = &[
    b"Tp00", b"Tp04", b"Tp08", b"Tp0C", b"Tp0G", b"Tp0K", b"Tp0O", b"Tp0R", b"Tp0U", b"Tp0X", b"Tp0a", b"Tp0d", b"Tp0g",
    b"Tp0j", b"Tp0m", b"Tp0p", b"Tp0u", b"Tp0y",
];
const M5_GPU: Keys = &[b"Tg0U", b"Tg0X", b"Tg0d", b"Tg0g", b"Tg0j", b"Tg1Y", b"Tg1c", b"Tg1g"];

const A18_CPU: Keys = &[b"Te05", b"Te0S", b"Tp05", b"Tp0D"];
const A18_GPU: Keys = &[b"Tg05", b"Tg0D", b"Tg0L", b"Tg0e"];

const BATTERY: Keys = &[b"TB1T", b"TB2T"];
const AIRFLOW: Keys = &[b"TaLP", b"TaRF"];

struct ChipKeys {
    cpu: Keys,
    gpu: Keys,
    memory: Keys,
}

/// The sensor tables for a chip, from its brand string, e.g. "Apple M1 Pro".
fn chip_keys_for(brand: &str) -> ChipKeys {
    if brand.contains("A18") {
        return ChipKeys { cpu: A18_CPU, gpu: A18_GPU, memory: NONE };
    }
    let big_chip = brand.contains("Pro") || brand.contains("Max") || brand.contains("Ultra");
    // Like atoi on what follows "Apple M": leading digits, else 0.
    let generation = brand.find("Apple M").map_or(0, |at| {
        brand[at + 7..].bytes().take_while(u8::is_ascii_digit).fold(0u32, |n, d| n * 10 + (d - b'0') as u32)
    });
    match generation {
        1 => ChipKeys { cpu: M1_CPU, gpu: M1_GPU, memory: M1_MEMORY },
        2 => ChipKeys { cpu: M2_CPU, gpu: M2_GPU, memory: NONE },
        3 => ChipKeys { cpu: M3_CPU, gpu: M3_GPU, memory: NONE },
        4 => ChipKeys { cpu: M4_CPU, gpu: if big_chip { M4_PRO_GPU } else { M4_GPU }, memory: M4_MEMORY },
        5 => ChipKeys { cpu: M5_CPU, gpu: M5_GPU, memory: NONE },
        _ => ChipKeys { cpu: NONE, gpu: NONE, memory: NONE },
    }
}

fn chip_keys() -> ChipKeys {
    let mut brand = [0u8; 128];
    sysctl(c"machdep.cpu.brand_string", &mut brand);
    let len = brand.iter().position(|&b| b == 0).unwrap_or(brand.len());
    chip_keys_for(core::str::from_utf8(&brand[..len]).unwrap_or(""))
}

pub struct Fan {
    pub name: String,
    pub rpm: f64,
    pub max_rpm: f64,
}

impl Fan {
    /// Share of the fan's maximum speed.
    pub fn percent(&self) -> i32 {
        if self.rpm < 2.0 || self.max_rpm < 2.0 {
            return 0;
        }
        (100 * self.rpm as i64 / self.max_rpm as i64) as i32
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    Cpu,
    Gpu,
    Memory,
    Battery,
    Airflow,
    PowerIn,
    SystemTotal,
    ThunderboltLeft,
    ThunderboltRight,
}

pub struct SensorReadings {
    pub fans: Vec<Fan>,
    // Hottest sensor of each group in °C; NaN when this Mac has none.
    pub cpu: f64,
    pub gpu: f64,
    pub memory: f64,
    pub battery: f64,
    pub airflow: f64,
    // Watts; NaN when the SMC doesn't expose the key.
    pub power_in: f64,
    pub system_total: f64,
    pub thunderbolt_left: f64,
    pub thunderbolt_right: f64,
}

impl SensorReadings {
    pub fn new() -> SensorReadings {
        SensorReadings {
            fans: Vec::new(),
            cpu: f64::NAN,
            gpu: f64::NAN,
            memory: f64::NAN,
            battery: f64::NAN,
            airflow: f64::NAN,
            power_in: f64::NAN,
            system_total: f64::NAN,
            thunderbolt_left: f64::NAN,
            thunderbolt_right: f64::NAN,
        }
    }

    fn field(&mut self, field: Field) -> &mut f64 {
        match field {
            Field::Cpu => &mut self.cpu,
            Field::Gpu => &mut self.gpu,
            Field::Memory => &mut self.memory,
            Field::Battery => &mut self.battery,
            Field::Airflow => &mut self.airflow,
            Field::PowerIn => &mut self.power_in,
            Field::SystemTotal => &mut self.system_total,
            Field::ThunderboltLeft => &mut self.thunderbolt_left,
            Field::ThunderboltRight => &mut self.thunderbolt_right,
        }
    }
}

struct TemperatureGroup {
    field: Field,
    keys: Vec<u32>,
    last: Vec<f64>,
}

struct PowerKey {
    field: Field,
    key: u32,
}

pub struct SensorMonitor {
    smc: Smc,
    fan_keys: Vec<u32>,
    groups: Vec<TemperatureGroup>,
    power: Vec<PowerKey>,
    readings: SensorReadings,
}

impl SensorMonitor {
    pub fn new() -> SensorMonitor {
        let mut monitor = SensorMonitor {
            smc: Smc::new(),
            fan_keys: Vec::new(),
            groups: Vec::new(),
            power: Vec::new(),
            readings: SensorReadings::new(),
        };
        if !monitor.smc.is_open() {
            return monitor;
        }

        let chip = chip_keys();
        monitor.add_group(Field::Cpu, chip.cpu);
        monitor.add_group(Field::Gpu, chip.gpu);
        monitor.add_group(Field::Memory, chip.memory);
        monitor.add_group(Field::Battery, BATTERY);
        monitor.add_group(Field::Airflow, AIRFLOW);

        let power = [
            PowerKey { field: Field::PowerIn, key: fourcc(b"PDTR") },          // DC in, from the charger
            PowerKey { field: Field::SystemTotal, key: fourcc(b"PSTR") },      // whole-system draw
            PowerKey { field: Field::ThunderboltLeft, key: fourcc(b"PU1R") },  // left USB-C/Thunderbolt ports
            PowerKey { field: Field::ThunderboltRight, key: fourcc(b"PU2R") }, // right USB-C/Thunderbolt port
        ];
        for p in power {
            if monitor.smc.read(p.key).is_some() {
                monitor.power.push(p);
            }
        }

        if let Some(count) = monitor.smc.read_str(b"FNum") {
            let fans = (count as i32).min(8);
            for i in 0..fans.max(0) {
                let digit = b'0' + i as u8;
                let max_rpm = monitor.smc.read_str(&[b'F', digit, b'M', b'x']).unwrap_or(0.0);
                let mut name = monitor.smc.read_string(&[b'F', digit, b'I', b'D']);
                if name.is_empty() {
                    name = if fans == 2 {
                        String::from(if i == 0 { "Left fan" } else { "Right fan" })
                    } else {
                        let mut s = String::from("Fan ");
                        push_int(&mut s, i as i64 + 1);
                        s
                    };
                }
                monitor.fan_keys.push(fourcc(&[b'F', digit, b'A', b'c']));
                monitor.readings.fans.push(Fan { name, rpm: 0.0, max_rpm });
            }
        }
        monitor.sample();
        monitor
    }

    fn add_group(&mut self, field: Field, keys: Keys) {
        let mut group = TemperatureGroup { field, keys: Vec::new(), last: Vec::new() };
        for key in keys {
            // Ignore sensors that read 0 or implausibly hot at startup.
            if let Some(value) = self.smc.read_str(key) {
                if value > 0.0 && value <= 110.0 {
                    group.keys.push(fourcc(key));
                    group.last.push(value);
                }
            }
        }
        if !group.keys.is_empty() {
            self.groups.push(group);
        }
    }

    fn sample_group(smc: &mut Smc, group: &mut TemperatureGroup, readings: &mut SensorReadings) {
        let cpu = group.field == Field::Cpu; // CPU sensors keep their last good value through glitches
        let mut hottest = f64::NAN;
        for (key, last) in group.keys.iter().zip(group.last.iter_mut()) {
            let reading = smc.read(*key);
            let value = if cpu {
                match reading {
                    Some(v) if (10.0..=120.0).contains(&v) => v,
                    _ => *last, // some M2 sensors glitch
                }
            } else {
                match reading {
                    Some(v) if v > 0.0 && v <= 110.0 => v,
                    _ => continue,
                }
            };
            *last = value;
            if hottest.is_nan() || value > hottest {
                hottest = value;
            }
        }
        *readings.field(group.field) = hottest;
    }

    /// The hottest CPU temperature only.
    pub fn sample_headline(&mut self) -> &SensorReadings {
        for group in self.groups.iter_mut().filter(|g| g.field == Field::Cpu) {
            Self::sample_group(&mut self.smc, group, &mut self.readings);
        }
        &self.readings
    }

    /// Fans, temperatures and power.
    pub fn sample(&mut self) -> &SensorReadings {
        for (i, key) in self.fan_keys.iter().enumerate() {
            if let Some(rpm) = self.smc.read(*key) {
                if rpm >= 0.0 {
                    self.readings.fans[i].rpm = rpm;
                }
            }
        }
        for group in self.groups.iter_mut() {
            Self::sample_group(&mut self.smc, group, &mut self.readings);
        }
        for p in &self.power {
            *self.readings.field(p.field) = match self.smc.read(p.key) {
                Some(watts) => watts.max(0.0),
                None => f64::NAN,
            };
        }
        &self.readings
    }

    pub fn readings(&self) -> &SensorReadings {
        &self.readings
    }

    #[cfg(feature = "demo")]
    pub fn readings_mut(&mut self) -> &mut SensorReadings {
        &mut self.readings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_tables_by_chip() {
        assert_eq!(chip_keys_for("Apple M1 Pro").cpu, M1_CPU);
        assert_eq!(chip_keys_for("Apple M1 Pro").memory, M1_MEMORY);
        assert_eq!(chip_keys_for("Apple M4").gpu, M4_GPU);
        assert_eq!(chip_keys_for("Apple M4 Max").gpu, M4_PRO_GPU);
        assert_eq!(chip_keys_for("Apple M5").cpu, M5_CPU);
        assert_eq!(chip_keys_for("Apple A18 Pro").cpu, A18_CPU);
        assert!(chip_keys_for("Intel").cpu.is_empty());
        assert!(chip_keys_for("Apple M").cpu.is_empty());
    }

    #[test]
    fn fan_percent() {
        let fan = |rpm, max| Fan { name: String::new(), rpm, max_rpm: max };
        assert_eq!(fan(2301.0, 6000.0).percent(), 38);
        assert_eq!(fan(1.0, 6000.0).percent(), 0);
        assert_eq!(fan(1000.0, 0.0).percent(), 0);
    }
}
