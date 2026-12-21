pub(crate) fn id_width(highest: Option<u32>) -> usize {
    highest.and_then(u32::checked_ilog10).map_or(1, |log| log as usize + 1)
}
