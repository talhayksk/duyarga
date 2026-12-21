//! Fixed vocabularies (schema-side English values, architecture §4.1).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

// `ts_rs` is referenced through the derive; the helper `#[ts(...)]` attribute is
// provided by `TS`. Exported via `#[ts(export)]` into `TS_RS_EXPORT_DIR`
// (packages/ui/src/generated) when `cargo test -p duyarga-contract` runs.
#[allow(unused_imports)]
use ts_rs::TS;

macro_rules! string_enum {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub enum $name {
            $(#[serde(rename = $wire)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }

            pub const ALL: &'static [$name] = &[$(Self::$variant),+];
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(format!(
                        "unknown {} value: {}",
                        stringify!($name),
                        other
                    )),
                }
            }
        }
    };
}

string_enum!(FindingStatus {
    Open => "open",
    UntouchedUserDecision => "untouched_user_decision",
    RiskAccepted => "risk_accepted",
    FixedUnverified => "fixed_unverified",
    Verified => "verified",
});

string_enum!(Severity {
    Critical => "critical",
    High => "high",
    Medium => "medium",
    Low => "low",
    Info => "info",
    Unknown => "unknown",
});

string_enum!(Origin {
    Code => "code",
    Secret => "secret",
    Dependency => "dependency",
    Active => "active",
});

string_enum!(Confidence {
    High => "high",
    Medium => "medium",
    Low => "low",
});

string_enum!(WorkspaceKind {
    Dotnet => "dotnet",
    Angular => "angular",
    DotnetAngular => "dotnet_angular",
    Unsupported => "unsupported",
});

string_enum!(ScanKind {
    Passive => "passive",
    Rescan => "rescan",
});

string_enum!(ScanTrigger {
    User => "user",
    Verification => "verification",
});

string_enum!(ScanStatus {
    Running => "running",
    Completed => "completed",
    Cancelled => "cancelled",
    Failed => "failed",
    Interrupted => "interrupted",
});

string_enum!(SessionStatus {
    Active => "active",
    Completed => "completed",
    Cancelled => "cancelled",
    Interrupted => "interrupted",
});

string_enum!(ConsentKind {
    PrivacyOnboarding => "privacy_onboarding",
    DActivation => "d_activation",
    DInstitutionStatement => "d_institution_statement",
    ExtensionActivation => "extension_activation",
});

string_enum!(ModuleStatus {
    Ready => "ready",
    Unavailable => "unavailable",
    NotConnected => "not_connected",
    DeviceLevel => "device_level",
});

string_enum!(ScanStep {
    Detect => "detect",
    DotnetRules => "dotnet_rules",
    AngularRules => "angular_rules",
    Secrets => "secrets",
    Dependencies => "dependencies",
    Report => "report",
});

impl Severity {
    /// Deterministic severity ordering used by `findings.list` (architecture §6.3 A3).
    pub fn rank(self) -> u8 {
        match self {
            Severity::Critical => 5,
            Severity::High => 4,
            Severity::Medium => 3,
            Severity::Low => 2,
            Severity::Info => 1,
            Severity::Unknown => 0,
        }
    }
}

impl FindingStatus {
    /// The five fixed statuses in UI display order.
    pub const UI_ORDER: &'static [FindingStatus] = &[
        FindingStatus::Open,
        FindingStatus::UntouchedUserDecision,
        FindingStatus::RiskAccepted,
        FindingStatus::FixedUnverified,
        FindingStatus::Verified,
    ];
}

impl ScanStep {
    /// The six passive scan steps in order (E-15).
    pub const ORDERED: &'static [ScanStep] = &[
        ScanStep::Detect,
        ScanStep::DotnetRules,
        ScanStep::AngularRules,
        ScanStep::Secrets,
        ScanStep::Dependencies,
        ScanStep::Report,
    ];
}
