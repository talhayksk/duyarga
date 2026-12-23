//! Request budget of one active run (architecture A6): `try_consume()` is called
//! immediately before every send (HTTP request, redirect hop or TLS handshake
//! probe). The cap is never exceeded: once exhausted, no further request is sent
//! and the run ends `completed` with stop reason `budget_exhausted`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    sent: u32,
    max: u32,
}

impl Budget {
    pub fn new(max: u32) -> Self {
        Self { sent: 0, max }
    }

    /// Consumes one unit. Returns `false` when the budget is exhausted (nothing consumed).
    pub fn try_consume(&mut self) -> bool {
        if self.sent >= self.max {
            return false;
        }
        self.sent += 1;
        true
    }

    pub fn sent(&self) -> u32 {
        self.sent
    }

    pub fn max(&self) -> u32 {
        self.max
    }

    pub fn remaining(&self) -> u32 {
        self.max.saturating_sub(self.sent)
    }
}
