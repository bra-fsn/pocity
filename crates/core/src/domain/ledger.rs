//! Ledger accounts and transaction kinds.
//!
//! Account text forms are the `game.ledger_entries.account` values.
//! Kind text forms are the `game.ledger_tx.kind` values.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::enums::UnknownEnum;
use super::{AccountId, CityId, IdParseError};

/// A ledger account.
///
/// Player, escrow, and deposit balances are never negative. `Mint` is the
/// source of new coins and goes negative as coins are created. `Burn` only
/// grows. A `Deposit` balance is the player's bank deposit and does not
/// change the coin supply: deposits and withdrawals move coins between
/// `player:` and `deposit:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerAccount {
    /// `player:<account_id>`.
    Player(AccountId),
    /// `escrow:<account_id>`.
    Escrow(AccountId),
    /// `deposit:<account_id>`.
    Deposit(AccountId),
    /// `treasury:<city_id>`.
    Treasury(CityId),
    /// `system:mint`.
    Mint,
    /// `system:burn`.
    Burn,
}

/// A ledger account string was not one of the known text forms.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LedgerParseError {
    /// The text had no `kind:id` split, or the kind is unknown.
    #[error("invalid ledger account {0}")]
    Account(String),
    /// The id half of the account did not parse.
    #[error("invalid ledger account id")]
    Id(#[from] IdParseError),
}

impl LedgerAccount {
    /// Parses `player:<uuid>`, `escrow:<uuid>`, `deposit:<uuid>`,
    /// `treasury:<city_id>`, `system:mint`, or `system:burn`.
    ///
    /// # Errors
    ///
    /// [`LedgerParseError`] when the text is not one of those forms.
    pub fn parse(text: &str) -> Result<Self, LedgerParseError> {
        let Some((kind, rest)) = text.split_once(':') else {
            return Err(LedgerParseError::Account(text.to_owned()));
        };
        match kind {
            "player" => Ok(Self::Player(rest.parse()?)),
            "escrow" => Ok(Self::Escrow(rest.parse()?)),
            "deposit" => Ok(Self::Deposit(rest.parse()?)),
            "treasury" => Ok(Self::Treasury(rest.parse()?)),
            "system" => match rest {
                "mint" => Ok(Self::Mint),
                "burn" => Ok(Self::Burn),
                _ => Err(LedgerParseError::Account(text.to_owned())),
            },
            _ => Err(LedgerParseError::Account(text.to_owned())),
        }
    }
}

impl fmt::Display for LedgerAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Player(id) => write!(f, "player:{id}"),
            Self::Escrow(id) => write!(f, "escrow:{id}"),
            Self::Deposit(id) => write!(f, "deposit:{id}"),
            Self::Treasury(id) => write!(f, "treasury:{id}"),
            Self::Mint => f.write_str("system:mint"),
            Self::Burn => f.write_str("system:burn"),
        }
    }
}

impl FromStr for LedgerAccount {
    type Err = LedgerParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

macro_rules! ledger_kinds {
    ($($variant:ident = $wire:literal),+ $(,)?) => {
        /// Why a balanced ledger transaction exists.
        ///
        /// New kinds are likely, so this enum is non-exhaustive.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[non_exhaustive]
        #[serde(rename_all = "snake_case")]
        pub enum LedgerKind {
            $(
                #[doc = concat!("Wire value `", $wire, "`.")]
                $variant
            ),+
        }

        impl LedgerKind {
            /// Every kind known to this crate.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Wire spelling stored on `game.ledger_tx.kind`.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }
        }

        impl fmt::Display for LedgerKind {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for LedgerKind {
            type Err = UnknownEnum;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($wire => Ok(Self::$variant),)+
                    _ => Err(UnknownEnum {
                        kind: "LedgerKind",
                        value: value.to_owned(),
                    }),
                }
            }
        }
    };
}

ledger_kinds! {
    StarterGrant = "starter_grant",
    Wage = "wage",
    NpcPurchase = "npc_purchase",
    Purchase = "purchase",
    NpcSaleRevenue = "npc_sale_revenue",
    PlotBuyNpc = "plot_buy_npc",
    PlotSellNpc = "plot_sell_npc",
    PlotP2p = "plot_p2p",
    TransferTax = "transfer_tax",
    Rent = "rent",
    PropertyTax = "property_tax",
    SalesTax = "sales_tax",
    Upkeep = "upkeep",
    Repair = "repair",
    Upgrade = "upgrade",
    StockCost = "stock_cost",
    StaffWage = "staff_wage",
    EducationFee = "education_fee",
    TravelFare = "travel_fare",
    InsurancePremium = "insurance_premium",
    InsurancePayout = "insurance_payout",
    Deposit = "deposit",
    Withdrawal = "withdrawal",
    DepositInterest = "deposit_interest",
    MortgageDisbursement = "mortgage_disbursement",
    MortgagePayment = "mortgage_payment",
    BidEscrow = "bid_escrow",
    BidRefund = "bid_refund",
    FireSale = "fire_sale",
    EscrowRelease = "escrow_release",
    FreshStartForfeit = "fresh_start_forfeit",
    CitySpend = "city_spend",
    StampReward = "stamp_reward",
    AdminAdjustment = "admin_adjustment",
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::AccountId;

    #[test]
    fn account_text_roundtrip() {
        let account = AccountId::from_uuid(uuid::Uuid::nil());
        let samples = [
            LedgerAccount::Player(account),
            LedgerAccount::Escrow(account),
            LedgerAccount::Deposit(account),
            LedgerAccount::Treasury(CityId::new(1_244_004)),
            LedgerAccount::Mint,
            LedgerAccount::Burn,
        ];
        for sample in samples {
            let text = sample.to_string();
            assert_eq!(LedgerAccount::parse(&text).expect("parse"), sample);
        }
        assert_eq!(
            LedgerAccount::Deposit(account).to_string(),
            format!("deposit:{account}")
        );
        assert!(LedgerAccount::parse("player").is_err());
        assert!(LedgerAccount::parse("system:printer").is_err());
        assert!(LedgerAccount::parse("nope:1").is_err());
    }

    #[test]
    fn every_kind_roundtrips() {
        for kind in LedgerKind::ALL {
            let text = kind.to_string();
            assert_eq!(text.parse::<LedgerKind>().expect("kind"), *kind);
            let json = serde_json::to_string(kind).expect("serialize");
            assert_eq!(json, format!("\"{text}\""));
        }
        assert_eq!(LedgerKind::AdminAdjustment.as_str(), "admin_adjustment");
        assert!("not_a_kind".parse::<LedgerKind>().is_err());
    }
}
