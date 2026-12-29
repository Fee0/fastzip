#[cfg(target_os = "linux")]
use std::collections::HashSet;
use std::num::NonZeroUsize;

pub(crate) fn usable_processors() -> usize {
    let reported = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    allowed_by_affinity().map_or(reported, |allowed| reported.min(allowed.get()))
}

pub(crate) fn usable_real_cores() -> Option<usize> {
    real_cores_allowed_by_affinity().filter(|&cores| cores > 0)
}

#[cfg(windows)]
fn real_cores_allowed_by_affinity() -> Option<usize> {
    let allowed = process_affinity_mask()?;
    let cores = real_core_masks()?;
    Some(cores.iter().filter(|&core| core & allowed != 0).count())
}

#[cfg(target_os = "linux")]
fn real_cores_allowed_by_affinity() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let allowed = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))?;
    let cores: Option<HashSet<String>> = processors_in_list(allowed)?
        .into_iter()
        .map(|processor| {
            let siblings =
                format!("/sys/devices/system/cpu/cpu{processor}/topology/thread_siblings_list");
            std::fs::read_to_string(siblings).ok()
        })
        .collect();
    cores.map(|cores| cores.len())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn real_cores_allowed_by_affinity() -> Option<usize> {
    None
}

#[cfg(target_os = "linux")]
fn processors_in_list(list: &str) -> Option<Vec<usize>> {
    let mut processors = Vec::new();
    for range in list.trim().split(',') {
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        processors.extend(first.parse::<usize>().ok()?..=last.parse().ok()?);
    }
    Some(processors)
}

#[cfg(windows)]
fn allowed_by_affinity() -> Option<NonZeroUsize> {
    NonZeroUsize::new(process_affinity_mask()?.count_ones() as usize)
}

#[cfg(not(windows))]
fn allowed_by_affinity() -> Option<NonZeroUsize> {
    None
}

#[cfg(windows)]
fn process_affinity_mask() -> Option<usize> {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};

    let mut process_mask = 0;
    let mut system_mask = 0;
    // SAFETY: The pseudo handle of the current process is always valid, and both masks are live
    // local variables that the call may write to.
    let succeeded =
        unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process_mask, &mut system_mask) };
    (succeeded != 0).then_some(process_mask)
}

#[cfg(windows)]
fn real_core_masks() -> Option<Vec<usize>> {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformation, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
    };

    const RECORD_LEN_BYTES: usize = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();

    let mut len_bytes = 0;
    // SAFETY: With a length of zero the call writes only the needed length, to a live local
    // variable.
    unsafe { GetLogicalProcessorInformation(std::ptr::null_mut(), &mut len_bytes) };
    let mut records = vec![
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default();
        (len_bytes as usize).div_ceil(RECORD_LEN_BYTES)
    ];
    // SAFETY: `records` has room for at least `len_bytes` bytes, and the call writes no more than
    // that.
    let succeeded = unsafe { GetLogicalProcessorInformation(records.as_mut_ptr(), &mut len_bytes) };
    records.truncate(len_bytes as usize / RECORD_LEN_BYTES);
    (succeeded != 0).then(|| {
        records
            .iter()
            .filter(|record| record.Relationship == RelationProcessorCore)
            .map(|record| record.ProcessorMask)
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_least_one_and_no_more_than_reported() {
        let reported = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        assert!((1..=reported).contains(&usable_processors()));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn real_cores_are_found_and_no_more_than_processors() {
        let reported = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        assert!((1..=reported).contains(&usable_real_cores().unwrap()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn processor_lists_mix_ranges_and_single_numbers() {
        assert_eq!(
            processors_in_list("\t0-2,5,8-9\n"),
            Some(vec![0, 1, 2, 5, 8, 9])
        );
        assert_eq!(processors_in_list(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn processors_sharing_a_core_count_as_one_real_core() {
        let masks = real_core_masks().unwrap();
        let processors: u32 = masks.iter().map(|core| core.count_ones()).sum();
        let distinct = masks.iter().fold(0, |all, core| all | core);
        assert_eq!(processors, distinct.count_ones());
    }

    #[cfg(windows)]
    #[test]
    fn windows_affinity_limits_are_respected_although_the_standard_library_ignores_them() {
        let everything_allowed = process_affinity_mask().unwrap();
        let one_processor = everything_allowed & everything_allowed.wrapping_neg();

        allow_processors(one_processor);
        let usable = (usable_processors(), usable_real_cores());
        allow_processors(everything_allowed);

        assert_eq!(usable, (1, Some(1)));
    }

    #[cfg(windows)]
    fn allow_processors(mask: usize) {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessAffinityMask};

        // SAFETY: The pseudo handle of the current process is always valid, and the call takes the
        // mask by value.
        let succeeded = unsafe { SetProcessAffinityMask(GetCurrentProcess(), mask) };
        assert_ne!(succeeded, 0);
    }
}
