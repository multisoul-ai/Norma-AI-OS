use norma::protocol::HostSchedule;

/// Only receipts for started corrections count. Review retries and transport retries do not.
pub fn quality_rounds(host: &HostSchedule) -> usize {
    host.receipts
        .keys()
        .filter(|key| key.starts_with("correction:"))
        .count()
}
