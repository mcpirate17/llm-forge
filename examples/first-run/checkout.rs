//! Dependency-free fixture for a read-only code inspection.

pub fn calculate_total(unit_price_cents: u64, quantity: u32) -> Option<u64> {
    unit_price_cents.checked_mul(u64::from(quantity))
}

pub fn format_receipt(total_cents: u64) -> String {
    format!("{}.{:02}", total_cents / 100, total_cents % 100)
}
