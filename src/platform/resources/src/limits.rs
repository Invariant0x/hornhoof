use crate::docker::HostInfo;
use serde::{Deserialize, Serialize};

const MIN_MEMORY: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Limits {
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub disk_gib: u32,
}

impl Limits {
    pub fn validate(&self) -> crate::Result<()> {
        if !(10..=100).contains(&self.cpu_pct) {
            return Err(format!(
                "Choose a CPU limit from 10% to 100%. Got {}%.",
                self.cpu_pct
            ));
        }
        if !(10..=100).contains(&self.ram_pct) {
            return Err(format!(
                "Choose a memory limit from 10% to 100%. Got {}%.",
                self.ram_pct
            ));
        }
        if !(1..=4096).contains(&self.disk_gib) {
            return Err(format!(
                "Choose a disk quota from 1 to 4096 GiB. Got {} GiB.",
                self.disk_gib
            ));
        }
        Ok(())
    }

    pub fn docker_args(&self, host: &HostInfo) -> crate::Result<Vec<String>> {
        self.validate()?;
        if host.cpus == 0 {
            return Err("Cannot determine the CPU count.".to_string());
        }
        if host.memory < MIN_MEMORY {
            return Err("Docker needs at least 64 MiB of memory.".to_string());
        }
        let hundredths = u64::from(host.cpus)
            .checked_mul(u64::from(self.cpu_pct))
            .ok_or_else(|| "CPU limit calculation overflowed.".to_string())?;
        let mem = u128::from(host.memory)
            .checked_mul(u128::from(self.ram_pct))
            .ok_or_else(|| "Memory limit calculation overflowed.".to_string())?
            / 100;
        let mem = u64::try_from(mem)
            .map_err(|_| "Memory limit calculation overflowed.".to_string())?
            .max(MIN_MEMORY);
        let mem = mem.to_string();
        Ok(vec![
            "--cpus".to_string(),
            format!("{}.{:02}", hundredths / 100, hundredths % 100),
            "--memory".to_string(),
            mem.clone(),
            "--memory-swap".to_string(),
            mem,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim(cpu_pct: u8, ram_pct: u8, disk_gib: u32) -> Limits {
        Limits {
            cpu_pct,
            ram_pct,
            disk_gib,
        }
    }

    #[test]
    fn validate_bounds() {
        assert!(lim(10, 10, 1).validate().is_ok());
        assert!(lim(100, 100, 4096).validate().is_ok());
        assert!(lim(9, 50, 20).validate().is_err());
        assert!(lim(50, 101, 20).validate().is_err());
        assert!(lim(50, 50, 0).validate().is_err());
        assert!(lim(50, 50, 4097).validate().is_err());
    }

    #[test]
    fn half_of_host() {
        let host = HostInfo {
            cpus: 8,
            memory: 16 << 30,
        };
        let args = lim(50, 50, 20).docker_args(&host).unwrap();
        let mem = (8u64 << 30).to_string();
        assert_eq!(
            args,
            vec!["--cpus", "4.00", "--memory", &mem, "--memory-swap", &mem]
        );
    }

    #[test]
    fn fractional_cpus() {
        let host = HostInfo {
            cpus: 1,
            memory: 1 << 30,
        };
        assert_eq!(lim(10, 100, 20).docker_args(&host).unwrap()[1], "0.10");
    }

    #[test]
    fn memory_has_safe_minimum() {
        let host = HostInfo {
            cpus: 2,
            memory: 100 << 20,
        };
        let args = lim(50, 10, 20).docker_args(&host).unwrap();
        assert_eq!(args[3], (64u64 << 20).to_string());
        let small = HostInfo {
            cpus: 2,
            memory: 32 << 20,
        };
        assert!(lim(50, 100, 20).docker_args(&small).is_err());
    }

    #[test]
    fn no_overflow_on_extreme_host() {
        let host = HostInfo {
            cpus: u32::MAX,
            memory: u64::MAX,
        };
        let args = lim(100, 100, 20).docker_args(&host).unwrap();
        assert_eq!(args[1], "4294967295.00");
        assert_eq!(args[3], u64::MAX.to_string());
    }

    #[test]
    fn invalid_limits_and_zero_cpus_rejected() {
        let host = HostInfo {
            cpus: 0,
            memory: 1 << 30,
        };
        assert!(lim(50, 50, 20).docker_args(&host).is_err());
        let ok = HostInfo {
            cpus: 4,
            memory: 1 << 30,
        };
        assert!(lim(5, 50, 20).docker_args(&ok).is_err());
    }
}
