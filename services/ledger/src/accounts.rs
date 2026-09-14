//! Chart of accounts — bootstrap and earned budgets are SEPARATE (invariant 6).

pub const CHART_OF_ACCOUNTS: &[(&str, &str)] = &[
    ("cash.bootstrap", "USDC treasury funded by the 50 USDC bootstrap; spends eat into it but the final 10 USDC is protected reserve"),
    ("cash.earned", "USDC credited ONLY from realized profit / validated savings"),
    ("revenue.realized", "settled payments, collected invoices (realization=realized)"),
    ("revenue.forecast", "issued invoices, expected yield (realization=forecast)"),
    ("expense.operating", "fees, vendor payments, refunds"),
    ("capital.owner", "owner capital account; capital.injected credits this"),
    ("reserve.loss", "booked losses against the protected reserve"),
];

pub fn account_name(id: &str) -> Option<&'static str> {
    CHART_OF_ACCOUNTS
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, desc)| *desc)
}
