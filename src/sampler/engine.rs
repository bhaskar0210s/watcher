use super::cpu::CpuMonitor;
use super::gpu::GpuMonitor;
use super::history::UsageHistory;
use super::memory::MemoryMonitor;
use super::sensors::SensorMonitor;

/// Everything the menu bar and the popups show, refreshed once per tick.
pub struct Engine {
    pub cpu: CpuMonitor,
    pub memory: MemoryMonitor,
    pub gpu: GpuMonitor,
    pub sensors: SensorMonitor,
    pub cpu_history: UsageHistory,
    pub memory_history: UsageHistory,
    pub gpu_history: UsageHistory,
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            cpu: CpuMonitor::new(),
            memory: MemoryMonitor::new(),
            gpu: GpuMonitor::new(),
            sensors: SensorMonitor::new(),
            cpu_history: UsageHistory::new(),
            memory_history: UsageHistory::new(),
            gpu_history: UsageHistory::new(),
        }
    }

    /// CPU, RAM and GPU keep their history even while the popup is closed. The
    /// SMC is only read for what is on screen: the hottest CPU temperature for
    /// the Sensors headline, everything else while the Sensors tab is open.
    pub fn tick(&mut self, sensor_headline: bool, sensors_visible: bool) {
        let total = self.cpu.sample().total;
        self.cpu_history.push(total as f32);
        let m = self.memory.sample();
        let used = if m.total > 0.0 { (m.used / m.total) as f32 } else { 0.0 };
        self.memory_history.push(used);
        let utilization = self.gpu.sample().utilization;
        self.gpu_history.push(utilization as f32);
        if sensors_visible {
            self.sensors.sample();
        } else if sensor_headline {
            self.sensors.sample_headline();
        }
    }
}
