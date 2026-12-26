//! Process counters for an explicitly requested spawn benchmark. Nothing
//! here is visible to gameplay. The driver reports the process's current
//! WDDM charge, not installed capacity, reserved budget or all system usage.
use super::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub(crate) struct Report {
    samples: u32,
    working_set_mib: Option<f64>,
    peak_working_set_mib: Option<f64>,
    gpu_samples: u32,
    peak_gpu_local_mib: Option<f64>,
    peak_gpu_nonlocal_mib: Option<f64>,
}

#[derive(Debug, Default)]
pub(super) struct Sampler {
    last: Option<Instant>,
    report: Report,
    #[cfg(windows)]
    adapters: Option<Vec<windows::Win32::Graphics::Dxgi::IDXGIAdapter3>>,
}

impl Sampler {
    pub(super) fn observe(&mut self, at: Instant) {
        if self
            .last
            .is_some_and(|t| at.saturating_duration_since(t) < Duration::from_millis(250))
        {
            return;
        }
        self.last = Some(at);
        let (rss, high) = crate::app::process_stats::working_set_mib();
        #[cfg(windows)]
        let gpu = query(self.adapters.get_or_insert_with(adapters));
        #[cfg(not(windows))]
        let gpu = None;
        self.report.record(rss, high, gpu);
    }
    pub(super) fn report(&self) -> Report {
        self.report.clone()
    }
}

impl Report {
    fn record(&mut self, rss: f64, high: f64, gpu: Option<(u64, u64)>) {
        if rss > 0.0 {
            self.samples += 1;
            self.working_set_mib = Some(rss);
            self.peak_working_set_mib =
                Some(self.peak_working_set_mib.unwrap_or(0.).max(high).max(rss));
        }
        // Some unsupported drivers return a pair of zeros for the entire
        // lifetime of a rendering process. Don't let that pass a budget.
        if let Some((local, shared)) = gpu.filter(|&(l, s)| l > 0 || s > 0) {
            self.gpu_samples += 1;
            let peak = |before: Option<f64>, bytes: u64| {
                Some(before.unwrap_or(0.).max(bytes as f64 / 1048576.))
            };
            self.peak_gpu_local_mib = peak(self.peak_gpu_local_mib, local);
            self.peak_gpu_nonlocal_mib = peak(self.peak_gpu_nonlocal_mib, shared);
        }
    }
}

#[cfg(windows)]
fn adapters() -> Vec<windows::Win32::Graphics::Dxgi::IDXGIAdapter3> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::core::Interface;
    // SAFETY: DXGI initializes and returns an owned COM interface on
    // success. The generated bindings check HRESULT and own all references.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return vec![];
    };
    (0..32)
        .map_while(|n| {
            // SAFETY: enumeration by ordinal is valid until DXGI reports end.
            unsafe { factory.EnumAdapters1(n) }.ok()
        })
        .filter_map(|a| a.cast().ok())
        .collect()
}

#[cfg(windows)]
fn query(adapters: &[windows::Win32::Graphics::Dxgi::IDXGIAdapter3]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Dxgi::{
        DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO,
    };
    let (mut local, mut shared) = (0_u64, 0_u64);
    let mut sampled = false;
    for adapter in adapters {
        let usage = |segment| {
            let mut out = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: a live adapter, its primary node, the documented
            // segment selector and a writable, correctly sized output.
            unsafe { adapter.QueryVideoMemoryInfo(0, segment, &mut out) }.ok()?;
            Some(out.CurrentUsage)
        };
        if let Some(bytes) = usage(DXGI_MEMORY_SEGMENT_GROUP_LOCAL) {
            local = local.checked_add(bytes)?;
            shared = shared
                .checked_add(usage(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL).unwrap_or_default())?;
            sampled = true;
        }
    }
    sampled.then_some((local, shared))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    #[test]
    fn sampling_does_not_treat_missing_counters_as_a_low_cost() {
        let mut report = Report::default();
        report.record(0., 0., Some((0, 0)));
        assert_eq!(report, Report::default());
        report.record(81., 88., Some((9 << 20, 4 << 20)));
        report.record(76., 83., Some((5 << 20, 8 << 20)));
        report.record(0., 0., None);
        assert_eq!(report.samples, 2);
        assert_eq!(report.working_set_mib, Some(76.));
        assert_eq!(report.peak_working_set_mib, Some(88.));
        assert_eq!(report.peak_gpu_local_mib, Some(9.));
        assert_eq!(report.peak_gpu_nonlocal_mib, Some(8.));
    }
}
