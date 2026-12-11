//! Plot and account lifecycle: the one implementation of "give a plot back",
//! "hand a plot to someone" and "start over".
//!
//! Admin tools, the API's fresh start and the tick's bankruptcy path all end
//! the same way: the holding disappears or changes owner, and everything that
//! hangs off it has to follow. Doing that in three places drifted (mortgages
//! kept charging a plot nobody owned, homes pointed at plots that were gone,
//! open auctions could sell a plot twice). These functions do it once, inside
//! the caller's transaction, and report what they did so the caller can build
//! its audit row, notifications and events.
//!
//! Every ledger leg uses a key derived from the thing it settles
//! ([`crate::ledger::derive_key`]), so running a step twice never pays twice.
//! Nothing here commits, and nothing publishes: the caller publishes
//! [`Notice`]s and its own events after the commit.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use terra_core::domain::{
    AccountId, AuctionId, CityId, Coins, LedgerAccount, LedgerKind, MortgageId, PlotId, RentalId,
    TxId,
};
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};
use crate::{bank, ledger, notifications};

/// What happens to the active mortgages on a plot that leaves its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MortgageTreatment {
    /// Write the debt off. No coins move; the mortgage becomes `defaulted`
    /// with its balance kept as the record of what was forgiven.
    Forgive,
    /// The mortgage account pays what its wallet can cover through the ledger
    /// (`mortgage_payment`, player to `system:burn`). A mortgage paid in full
    /// is `repaid`; any rest is written off as `defaulted`.
    Settle,
}

/// A notification row written by a lifecycle function.
///
/// The row is already inserted. Publish `player.<account>.notify` with
/// `{id, kind, payload}` after the commit (events.md).
#[derive(Debug, Clone)]
pub struct Notice {
    /// Recipient.
    pub account: AccountId,
    /// `game.notifications.id`.
    pub id: Uuid,
    /// Notification kind.
    pub kind: &'static str,
    /// Notification payload.
    pub payload: Value,
}

/// A ledger transaction posted by a lifecycle function.
#[derive(Debug, Clone)]
pub struct PostedLine {
    /// Kind of the transaction.
    pub kind: LedgerKind,
    /// Its id.
    pub tx_id: TxId,
    /// Its lines.
    pub lines: Vec<(LedgerAccount, Coins)>,
}

/// One mortgage closed by a release or transfer.
#[derive(Debug, Clone, Copy)]
pub struct MortgageOutcome {
    /// The mortgage.
    pub mortgage_id: MortgageId,
    /// Its borrower.
    pub account: AccountId,
    /// Paid through the ledger now.
    pub paid: Coins,
    /// Balance written off.
    pub written_off: Coins,
}

/// One rental ended by a release or fresh start.
#[derive(Debug, Clone, Copy)]
pub struct EndedRental {
    /// The rental.
    pub rental_id: RentalId,
    /// Its tenant, if a player.
    pub tenant: Option<AccountId>,
}

/// Everything a lifecycle step changed besides the main row.
#[derive(Debug, Clone, Default)]
pub struct Footprint {
    /// Open auction that was cancelled, with its bids refunded from escrow.
    pub cancelled_auction: Option<AuctionId>,
    /// Bidders refunded, and how much.
    pub refunds: Vec<(AccountId, Coins)>,
    /// Listings deleted.
    pub listings_deleted: u64,
    /// Rentals ended.
    pub rentals_ended: Vec<EndedRental>,
    /// Mortgages closed.
    pub mortgages: Vec<MortgageOutcome>,
    /// Avatars whose home was cleared (now `homeless`).
    pub homes_cleared: Vec<AccountId>,
    /// Businesses closed.
    pub businesses_closed: u64,
    /// Ledger transactions posted.
    pub posts: Vec<PostedLine>,
    /// Notifications written.
    pub notices: Vec<Notice>,
}

impl Footprint {
    fn absorb(&mut self, other: Footprint) {
        if other.cancelled_auction.is_some() {
            self.cancelled_auction = other.cancelled_auction;
        }
        self.refunds.extend(other.refunds);
        self.listings_deleted += other.listings_deleted;
        self.rentals_ended.extend(other.rentals_ended);
        self.mortgages.extend(other.mortgages);
        self.homes_cleared.extend(other.homes_cleared);
        self.businesses_closed += other.businesses_closed;
        self.posts.extend(other.posts);
        self.notices.extend(other.notices);
    }
}

/// How to release a plot.
#[derive(Debug, Clone, Copy)]
pub struct ReleaseOptions<'a> {
    /// Game time of the release, stored as `rentals.ended_at`.
    pub at: DateTime<Utc>,
    /// Release a frozen plot too (account erasure and fresh start).
    pub force_frozen: bool,
    /// Treatment of the plot's active mortgages.
    pub mortgages: MortgageTreatment,
    /// Why, as a short key (`admin_return`, `fresh_start`, `bankruptcy`). It
    /// goes into ledger meta and notification payloads.
    pub reason: &'a str,
    /// Notify the former owner with `plot_returned`.
    pub notify_owner: bool,
}

/// The result of [`release_plot`].
#[derive(Debug, Clone)]
pub struct Released {
    /// The plot.
    pub plot_id: PlotId,
    /// Its city.
    pub city_id: CityId,
    /// The owner it had.
    pub owner: Option<AccountId>,
    /// What else changed.
    pub footprint: Footprint,
}

/// Gives a plot back to the NPC pool.
///
/// In order, inside the caller's transaction:
///
/// 1. locks the holding (`NotFound` when it does not exist, `plot_frozen`
///    unless `force_frozen`);
/// 2. cancels the open auction and refunds every bid from escrow
///    (`bid_refund`), with an `auction_lost` notice per bidder;
/// 3. deletes the listing;
/// 4. closes the plot's active mortgages per `opts.mortgages`;
/// 5. ends the open rentals, with a `rental_ended` notice per tenant;
/// 6. sets every avatar whose home is this plot to `homeless`;
/// 7. closes the businesses on the plot;
/// 8. deletes the holding.
///
/// Writes `game.holdings`, `game.auctions`, `game.market_listings`,
/// `game.mortgages`, `game.rentals`, `game.avatars`, `game.businesses`,
/// `game.notifications` and, through the ledger, `game.ledger_*` and
/// `game.balances`. Locks the holding, the auction, the mortgages, then the
/// balance rows `game.post_tx` needs.
///
/// # Errors
///
/// [`DbError::NotFound`], [`DbError::Constraint`]`("plot_frozen")`, or a ledger
/// or SQL error. Any error leaves the transaction to be rolled back.
pub async fn release_plot(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    opts: &ReleaseOptions<'_>,
) -> Result<Released, DbError> {
    let held = lock_holding(tx, plot).await?;
    if held.frozen && !opts.force_frozen {
        return Err(DbError::Constraint("plot_frozen".to_owned()));
    }
    let mut footprint = Footprint::default();
    cancel_open_auction(tx, plot, held.city_id, opts.reason, &mut footprint).await?;
    footprint.listings_deleted = delete_listing(tx, plot).await?;
    settle_mortgages(tx, plot, opts, &mut footprint).await?;
    end_plot_rentals(tx, plot, opts, &mut footprint).await?;
    footprint.homes_cleared = clear_homes(tx, plot).await?;
    footprint.businesses_closed = close_businesses_on_plot(tx, plot).await?;
    sqlx::query("delete from game.holdings where plot_id = $1")
        .bind(plot.as_str())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    if opts.notify_owner
        && let Some(owner) = held.owner
    {
        notice(
            tx,
            &mut footprint,
            owner,
            "plot_returned",
            json!({"plot_id": plot.as_str(), "reason": opts.reason}),
        )
        .await?;
    }
    Ok(Released {
        plot_id: plot.clone(),
        city_id: held.city_id,
        owner: held.owner,
        footprint,
    })
}

/// How to transfer a plot.
#[derive(Debug, Clone, Copy)]
pub struct TransferOptions<'a> {
    /// Game time, for `acquired_at`.
    pub at: DateTime<Utc>,
    /// Price paid by the new owner to the old one (`plot_p2p`). Zero is a gift.
    pub payment: Coins,
    /// Treatment of the old owner's mortgages on the plot, settled after the
    /// payment lands.
    pub mortgages: MortgageTreatment,
    /// Extra ledger meta for the payment, for example the admin and reason.
    pub meta: &'a Value,
    /// Idempotency key of the payment, if the caller has one.
    pub idem: Option<Uuid>,
    /// Why, as a short key.
    pub reason: &'a str,
}

/// The result of [`transfer_plot`].
#[derive(Debug, Clone)]
pub struct Transferred {
    /// The plot.
    pub plot_id: PlotId,
    /// Its city.
    pub city_id: CityId,
    /// The previous owner, if any.
    pub from: Option<AccountId>,
    /// The new owner.
    pub to: AccountId,
    /// The `plot_p2p` payment, when `payment` was positive.
    pub payment_tx: Option<TxId>,
    /// What else changed.
    pub footprint: Footprint,
}

/// Hands a plot to another player.
///
/// Locks the holding (frozen is rejected with `plot_frozen`), then:
///
/// 1. pays the old owner (`plot_p2p`, new owner to old owner) when
///    `opts.payment` is positive;
/// 2. closes the old owner's mortgages on the plot per `opts.mortgages`;
/// 3. cancels the open auction and refunds its bids, deletes the listing;
/// 4. points live rentals at the new owner as landlord;
/// 5. clears the old owner's home when it was this plot;
/// 6. closes the businesses on the plot (they belong to the old owner);
/// 7. resets a bankrupt plot to `owned` (the fire sale is over);
/// 8. sets the owner and `acquired_at`, and `acquired_price` when paid.
///
/// # Errors
///
/// [`DbError::NotFound`] (plot or new owner), [`DbError::Constraint`]
/// (`plot_frozen`, `to_account` when the new owner already owns it, `payment`
/// when a payment has no old owner), [`DbError::InsufficientFunds`], or a SQL
/// error.
pub async fn transfer_plot(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    to: AccountId,
    opts: &TransferOptions<'_>,
) -> Result<Transferred, DbError> {
    transfer_inner(tx, plot, to, opts, Sale::Peer).await
}

/// How the sale that moves a plot was settled.
#[derive(Debug, Clone, Copy)]
enum Sale {
    /// A player-to-player sale. The open auction is cancelled and refunded.
    Peer,
    /// A fire sale the tick settled in the ledger. The auction is marked
    /// settled and the winner's price becomes `acquired_price`.
    FireSale { auction: Uuid, price: i64 },
}

/// Moves a plot to the winner of a fire sale the tick has already paid.
///
/// The tick posts the money first (winner's escrow to the treasury for the
/// arrears and to the former owner's escrow for the rest, losing bids
/// refunded), under a lock on the winner's bid row, and calls this only when
/// that went through. This does everything else that [`transfer_plot`] does: the
/// auction is marked `settled`, mortgages of the former owner are settled or
/// written off, the listing is deleted, rentals follow the new landlord, the
/// former owner's home is cleared and their businesses on the plot are
/// closed, and the plot becomes `owned` with its arrears cleared.
///
/// # Errors
///
/// [`DbError::NotFound`] (plot or winner), [`DbError::Constraint`]
/// (`plot_frozen`, `to_account`, and `auction_closed` when the auction is not
/// open on this plot any more: the plot must not change hands, and the caller
/// rolls back what it did for this sale, the writes of this call included), or
/// a ledger or SQL error.
pub async fn settle_fire_sale_transfer(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    winner: AccountId,
    auction: AuctionId,
    price: Coins,
    at: DateTime<Utc>,
) -> Result<Transferred, DbError> {
    let meta = json!({"auction_id": auction.as_uuid(), "reason": "fire_sale"});
    let opts = TransferOptions {
        at,
        payment: Coins::from_centi(0),
        mortgages: MortgageTreatment::Settle,
        meta: &meta,
        idem: None,
        reason: "fire_sale",
    };
    transfer_inner(
        tx,
        plot,
        winner,
        &opts,
        Sale::FireSale {
            auction: auction.as_uuid(),
            price: price.centi(),
        },
    )
    .await
}

#[allow(clippy::too_many_lines)]
async fn transfer_inner(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    to: AccountId,
    opts: &TransferOptions<'_>,
    sale: Sale,
) -> Result<Transferred, DbError> {
    if opts.payment.centi() < 0 {
        return Err(DbError::Constraint("payment".to_owned()));
    }
    let exists: Option<Uuid> =
        sqlx::query_scalar("select account_id from game.accounts where account_id = $1")
            .bind(to.as_uuid())
            .fetch_optional(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if exists.is_none() {
        return Err(DbError::NotFound);
    }
    let held = lock_holding(tx, plot).await?;
    if held.frozen {
        return Err(DbError::Constraint("plot_frozen".to_owned()));
    }
    if held.owner == Some(to) {
        return Err(DbError::Constraint("to_account".to_owned()));
    }
    let mut footprint = Footprint::default();
    let payment_tx = pay_seller(tx, plot, to, &held, opts, &mut footprint).await?;
    let release = ReleaseOptions {
        at: opts.at,
        force_frozen: false,
        mortgages: opts.mortgages,
        reason: opts.reason,
        notify_owner: false,
    };
    settle_mortgages(tx, plot, &release, &mut footprint).await?;
    match sale {
        Sale::Peer => {
            cancel_open_auction(tx, plot, held.city_id, opts.reason, &mut footprint).await?;
        }
        Sale::FireSale { auction, price } => {
            let settled = sqlx::query(
                "update game.auctions
                 set status = 'settled', winner = $2, winning_bid = $3
                 where auction_id = $1 and status = 'open' and plot_id = $4",
            )
            .bind(auction)
            .bind(to.as_uuid())
            .bind(price)
            .bind(plot.as_str())
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
            // The plot must not change hands unless this auction was open on
            // it: the caller has paid on that assumption.
            if settled.rows_affected() != 1 {
                return Err(DbError::Constraint("auction_closed".to_owned()));
            }
        }
    }
    footprint.listings_deleted = delete_listing(tx, plot).await?;
    // The seller's businesses cannot stay on the buyer's plot.
    footprint.businesses_closed = close_businesses_on_plot(tx, plot).await?;
    sqlx::query(
        "update game.rentals set landlord = $2
         where plot_id = $1 and status <> 'ended' and landlord is distinct from $2",
    )
    .bind(plot.as_str())
    .bind(to.as_uuid())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if let Some(seller) = held.owner {
        let cleared: Vec<Uuid> = sqlx::query_scalar(
            "update game.avatars set home_plot_id = null, housing = 'homeless'
             where home_plot_id = $1 and account_id = $2
             returning account_id",
        )
        .bind(plot.as_str())
        .bind(seller.as_uuid())
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?;
        footprint
            .homes_cleared
            .extend(cleared.into_iter().map(AccountId::from_uuid));
    }
    let (acquired_price, fresh_arrears) = match sale {
        Sale::Peer => (opts.payment.centi(), false),
        Sale::FireSale { price, .. } => (price, true),
    };
    sqlx::query(
        "update game.holdings
         set owner = $2,
             acquired_at = $3,
             acquired_price = case when $4 > 0 then $4 else acquired_price end,
             status = case when status = 'bankrupt' then 'owned' else status end,
             bankrupt_since = null,
             fire_sale_price = null,
             tax_arrears = case when $5 then 0 else tax_arrears end,
             arrears_since = case when $5 then null else arrears_since end
         where plot_id = $1",
    )
    .bind(plot.as_str())
    .bind(to.as_uuid())
    .bind(opts.at)
    .bind(acquired_price)
    .bind(fresh_arrears)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(Transferred {
        plot_id: plot.clone(),
        city_id: held.city_id,
        from: held.owner,
        to,
        payment_tx,
        footprint,
    })
}

/// How to wipe an account.
#[derive(Debug, Clone, Copy)]
pub struct FreshStartOptions<'a> {
    /// The account.
    pub account: AccountId,
    /// Game time: `fresh_start_at`, `rentals.ended_at`.
    pub at: DateTime<Utc>,
    /// Idempotency key of the `fresh_start_forfeit` post. A replay of the same
    /// request must pass the same key.
    pub idem: Uuid,
    /// Why, as a short key (`fresh_start`, `admin_erase`).
    pub reason: &'a str,
    /// Replace the email and display name (account erasure). `None` keeps them.
    pub anonymise: Option<Anonymise<'a>>,
    /// Bump `session_ver`, signing every session of the account out (an admin
    /// erase). A player's own fresh start passes false: the caller keeps the
    /// session, and no stale copy of `session_ver` is written back, which
    /// could undo a force-logout made meanwhile.
    pub bump_session: bool,
}

/// New identity for an erased account.
#[derive(Debug, Clone, Copy)]
pub struct Anonymise<'a> {
    /// Placeholder email, unique.
    pub email: &'a str,
    /// Placeholder display name.
    pub display_name: &'a str,
}

/// The result of [`fresh_start`].
#[derive(Debug, Clone)]
pub struct FreshStarted {
    /// Plots returned to the pool.
    pub plots: Vec<Released>,
    /// Wallet, escrow and deposit burned, in centi-coins.
    pub forfeited: Coins,
    /// The `fresh_start_forfeit` transaction, when anything was burned.
    pub forfeit_tx: Option<TxId>,
    /// Whether an avatar row was deleted.
    pub avatar_deleted: bool,
    /// Everything done, per-plot footprints merged (the copy in each
    /// [`Released`] is the same data; use this one to avoid doubles).
    pub footprint: Footprint,
}

/// Starts an account over, or erases it.
///
/// Locks the account row, then:
///
/// 1. releases every plot the account owns ([`release_plot`], forced, mortgages
///    forgiven, no `plot_returned` notice);
/// 2. ends the rentals where the account is tenant and closes its businesses;
/// 3. drops its bids in open auctions (the escrow behind them is burned next);
/// 4. writes off any mortgage still active under the account;
/// 5. burns wallet, escrow and deposit in one `fresh_start_forfeit` post to
///    `system:burn`, and zeroes the `game.deposits` mirror;
/// 6. deletes the avatar;
/// 7. sets `fresh_start_at`, `onboarded = false`, bumps `session_ver` when
///    `bump_session` is set, and anonymises email and name when asked.
///
/// The cooldown (`fresh_start_cooldown_days`) is the caller's check. The new
/// `fresh_start_at` gives the next onboarding its own starter grant
/// ([`ledger::starter_grant_key`] is keyed on it).
///
/// # Errors
///
/// [`DbError::NotFound`] when the account does not exist, or a SQL / ledger error.
pub async fn fresh_start(
    tx: &mut Tx<'_>,
    opts: &FreshStartOptions<'_>,
) -> Result<FreshStarted, DbError> {
    let account = opts.account;
    let locked: Option<Uuid> =
        sqlx::query_scalar("select account_id from game.accounts where account_id = $1 for update")
            .bind(account.as_uuid())
            .fetch_optional(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if locked.is_none() {
        return Err(DbError::NotFound);
    }
    let mut out = FreshStarted {
        plots: Vec::new(),
        forfeited: Coins::ZERO,
        forfeit_tx: None,
        avatar_deleted: false,
        footprint: Footprint::default(),
    };

    let plots: Vec<String> = sqlx::query_scalar(
        "select plot_id from game.holdings where owner = $1 order by plot_id for update",
    )
    .bind(account.as_uuid())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    for text in plots {
        let plot = crate::encode::parse_plot(text)?;
        let released = release_plot(
            tx,
            &plot,
            &ReleaseOptions {
                at: opts.at,
                force_frozen: true,
                mortgages: MortgageTreatment::Forgive,
                reason: opts.reason,
                notify_owner: false,
            },
        )
        .await?;
        out.footprint.absorb(released.footprint.clone());
        out.plots.push(released);
    }

    end_tenancies(tx, account, opts, &mut out.footprint).await?;
    let closed = sqlx::query(
        "update game.businesses set status = 'closed' where owner = $1 and status <> 'closed'",
    )
    .bind(account.as_uuid())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    out.footprint.businesses_closed += closed.rows_affected();

    sqlx::query(
        "delete from game.bids as b using game.auctions as a
         where a.auction_id = b.auction_id and a.status = 'open' and b.bidder = $1",
    )
    .bind(account.as_uuid())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    sqlx::query(
        "update game.mortgages set status = 'defaulted'
         where account_id = $1 and status = 'active'",
    )
    .bind(account.as_uuid())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;

    forfeit(tx, opts, &mut out).await?;

    let avatar = sqlx::query("delete from game.avatars where account_id = $1")
        .bind(account.as_uuid())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    out.avatar_deleted = avatar.rows_affected() > 0;

    let (email, name) = match opts.anonymise {
        Some(who) => (Some(who.email), Some(who.display_name)),
        None => (None, None),
    };
    sqlx::query(
        "update game.accounts
         set fresh_start_at = $2,
             onboarded = false,
             session_ver = session_ver + case when $5 then 1 else 0 end,
             email = coalesce($3, email),
             display_name = coalesce($4, display_name)
         where account_id = $1",
    )
    .bind(account.as_uuid())
    .bind(opts.at)
    .bind(email)
    .bind(name)
    .bind(opts.bump_session)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(out)
}

/// The result of [`reset_onboarding`].
#[derive(Debug, Clone, Default)]
pub struct OnboardingReset {
    /// Whether an avatar row was deleted.
    pub avatar_deleted: bool,
    /// Rentals the account held as tenant, ended.
    pub footprint: Footprint,
}

/// Lets an account go through onboarding again.
///
/// Deletes the avatar (so the next onboarding can insert one), ends the rentals
/// where the account is a tenant (the new avatar starts without a home), and
/// sets `onboarded = false`. Wallet, plots and businesses are untouched. The
/// starter grant is keyed on the account and its `fresh_start_at`
/// ([`ledger::starter_grant_key`]), which this leaves alone, so a second
/// onboarding replays the first grant rather than minting another.
///
/// # Errors
///
/// [`DbError::NotFound`] when the account does not exist.
pub async fn reset_onboarding(
    tx: &mut Tx<'_>,
    account: AccountId,
    at: DateTime<Utc>,
) -> Result<OnboardingReset, DbError> {
    let updated: Option<Uuid> = sqlx::query_scalar(
        "update game.accounts set onboarded = false where account_id = $1 returning account_id",
    )
    .bind(account.as_uuid())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if updated.is_none() {
        return Err(DbError::NotFound);
    }
    let mut out = OnboardingReset::default();
    let opts = FreshStartOptions {
        account,
        at,
        idem: Uuid::nil(),
        reason: "reset_onboarding",
        anonymise: None,
        bump_session: false,
    };
    end_tenancies(tx, account, &opts, &mut out.footprint).await?;
    match crate::avatars::delete(tx, account).await {
        Ok(()) => out.avatar_deleted = true,
        Err(DbError::NotFound) => {}
        Err(err) => return Err(err),
    }
    Ok(out)
}

/// Cancels the open auction on a plot and refunds its bids from escrow.
///
/// Used by [`release_plot`] and [`transfer_plot`]; public for the admin's
/// "cancel auction". Returns the footprint, which is empty when no auction is
/// open. Writes `game.auctions` and the ledger; locks the auction row.
///
/// # Errors
///
/// A SQL or ledger error. A bid that its bidder's escrow no longer covers is
/// refunded as far as the escrow reaches; the rest is voided.
pub async fn cancel_plot_auction(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    city_id: CityId,
    reason: &str,
) -> Result<Footprint, DbError> {
    let mut footprint = Footprint::default();
    cancel_open_auction(tx, plot, city_id, reason, &mut footprint).await?;
    Ok(footprint)
}

struct Held {
    owner: Option<AccountId>,
    city_id: CityId,
    frozen: bool,
}

async fn pay_seller(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    to: AccountId,
    held: &Held,
    opts: &TransferOptions<'_>,
    footprint: &mut Footprint,
) -> Result<Option<TxId>, DbError> {
    if opts.payment.centi() <= 0 {
        return Ok(None);
    }
    let Some(seller) = held.owner else {
        return Err(DbError::Constraint("payment".to_owned()));
    };
    let debit = Coins::from_centi(
        opts.payment
            .centi()
            .checked_neg()
            .ok_or_else(|| DbError::Constraint("payment".to_owned()))?,
    );
    let lines = vec![
        (LedgerAccount::Player(to), debit),
        (LedgerAccount::Player(seller), opts.payment),
    ];
    let id = ledger::post(
        tx,
        LedgerKind::PlotP2p,
        opts.idem,
        None,
        Some(held.city_id),
        Some(plot),
        opts.meta,
        &lines,
    )
    .await?;
    footprint.posts.push(PostedLine {
        kind: LedgerKind::PlotP2p,
        tx_id: id,
        lines,
    });
    Ok(Some(id))
}

async fn lock_holding(tx: &mut Tx<'_>, plot: &PlotId) -> Result<Held, DbError> {
    let row: Option<(Option<Uuid>, i64, bool)> = sqlx::query_as(
        "select owner, city_id, frozen from game.holdings where plot_id = $1 for update",
    )
    .bind(plot.as_str())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let (owner, city, frozen) = row.ok_or(DbError::NotFound)?;
    Ok(Held {
        owner: owner.map(AccountId::from_uuid),
        city_id: CityId::new(city),
        frozen,
    })
}

async fn notice(
    tx: &mut Tx<'_>,
    footprint: &mut Footprint,
    account: AccountId,
    kind: &'static str,
    payload: Value,
) -> Result<(), DbError> {
    let id = notifications::create(tx, account, kind, &payload).await?;
    footprint.notices.push(Notice {
        account,
        id,
        kind,
        payload,
    });
    Ok(())
}

async fn cancel_open_auction(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    city_id: CityId,
    reason: &str,
    footprint: &mut Footprint,
) -> Result<(), DbError> {
    let auction: Option<Uuid> = sqlx::query_scalar(
        "select auction_id from game.auctions where plot_id = $1 and status = 'open' for update",
    )
    .bind(plot.as_str())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let Some(auction) = auction else {
        return Ok(());
    };
    let bids: Vec<(Uuid, i64)> = sqlx::query_as(
        "select bidder, amount from game.bids where auction_id = $1 order by bidder",
    )
    .bind(auction)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    for (bidder, amount) in bids {
        let bidder = AccountId::from_uuid(bidder);
        // A bid is backed by escrow, but the escrow can have been drawn down
        // (a reset onboarding, an admin adjustment). Refund what is there and
        // void the rest; failing here would stall the caller's transaction.
        let escrow = ledger::balance(tx, &LedgerAccount::Escrow(bidder))
            .await?
            .centi()
            .max(0);
        let amount = amount.min(escrow);
        if amount > 0 {
            let credit = Coins::from_centi(amount);
            let debit = Coins::from_centi(-amount);
            let lines = vec![
                (LedgerAccount::Escrow(bidder), debit),
                (LedgerAccount::Player(bidder), credit),
            ];
            let meta = json!({"auction_id": auction, "reason": reason});
            let tx_id = ledger::post(
                tx,
                LedgerKind::BidRefund,
                Some(ledger::derive_key(
                    auction,
                    &format!("cancel_refund:{bidder}"),
                )),
                None,
                Some(city_id),
                Some(plot),
                &meta,
                &lines,
            )
            .await?;
            footprint.posts.push(PostedLine {
                kind: LedgerKind::BidRefund,
                tx_id,
                lines,
            });
            footprint.refunds.push((bidder, credit));
        }
        notice(
            tx,
            footprint,
            bidder,
            "auction_lost",
            json!({"auction_id": auction, "plot_id": plot.as_str()}),
        )
        .await?;
    }
    sqlx::query("update game.auctions set status = 'cancelled' where auction_id = $1")
        .bind(auction)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    footprint.cancelled_auction = Some(AuctionId::from_uuid(auction));
    Ok(())
}

async fn delete_listing(tx: &mut Tx<'_>, plot: &PlotId) -> Result<u64, DbError> {
    let done = sqlx::query("delete from game.market_listings where plot_id = $1")
        .bind(plot.as_str())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(done.rows_affected())
}

async fn settle_mortgages(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    opts: &ReleaseOptions<'_>,
    footprint: &mut Footprint,
) -> Result<(), DbError> {
    let rows: Vec<(Uuid, Uuid, i64)> = sqlx::query_as(
        "select mortgage_id, account_id, balance from game.mortgages
         where plot_id = $1 and status = 'active'
         order by mortgage_id for update",
    )
    .bind(plot.as_str())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    for (id, borrower, balance) in rows {
        let mortgage = MortgageId::from_uuid(id);
        let borrower = AccountId::from_uuid(borrower);
        let mut paid = 0_i64;
        if opts.mortgages == MortgageTreatment::Settle && balance > 0 {
            let wallet = ledger::balance(tx, &LedgerAccount::Player(borrower)).await?;
            paid = balance.min(wallet.centi());
        }
        if paid > 0 {
            let lines = vec![
                (LedgerAccount::Player(borrower), Coins::from_centi(-paid)),
                (LedgerAccount::Burn, Coins::from_centi(paid)),
            ];
            let tx_id = ledger::post(
                tx,
                LedgerKind::MortgagePayment,
                Some(ledger::derive_key(id, "release_settle")),
                None,
                None,
                Some(plot),
                &json!({"mortgage_id": id, "reason": opts.reason}),
                &lines,
            )
            .await?;
            footprint.posts.push(PostedLine {
                kind: LedgerKind::MortgagePayment,
                tx_id,
                lines,
            });
            bank::record_payment(tx, mortgage, Coins::from_centi(paid)).await?;
        }
        let rest = balance - paid;
        if rest > 0 {
            sqlx::query("update game.mortgages set status = 'defaulted' where mortgage_id = $1")
                .bind(id)
                .execute(tx.as_executor())
                .await
                .map_err(map_sql)?;
        }
        footprint.mortgages.push(MortgageOutcome {
            mortgage_id: mortgage,
            account: borrower,
            paid: Coins::from_centi(paid),
            written_off: Coins::from_centi(rest),
        });
    }
    Ok(())
}

async fn end_plot_rentals(
    tx: &mut Tx<'_>,
    plot: &PlotId,
    opts: &ReleaseOptions<'_>,
    footprint: &mut Footprint,
) -> Result<(), DbError> {
    let ended: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "update game.rentals set status = 'ended', ended_at = $2
         where plot_id = $1 and status <> 'ended'
         returning rental_id, tenant",
    )
    .bind(plot.as_str())
    .bind(opts.at)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    for (rental, tenant) in ended {
        let tenant = tenant.map(AccountId::from_uuid);
        footprint.rentals_ended.push(EndedRental {
            rental_id: RentalId::from_uuid(rental),
            tenant,
        });
        if let Some(tenant) = tenant {
            notice(
                tx,
                footprint,
                tenant,
                "rental_ended",
                json!({"rental_id": rental, "plot_id": plot.as_str(), "reason": opts.reason}),
            )
            .await?;
        }
    }
    Ok(())
}

async fn end_tenancies(
    tx: &mut Tx<'_>,
    account: AccountId,
    opts: &FreshStartOptions<'_>,
    footprint: &mut Footprint,
) -> Result<(), DbError> {
    let ended: Vec<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "update game.rentals set status = 'ended', ended_at = $2
         where tenant = $1 and status <> 'ended'
         returning rental_id, plot_id, landlord",
    )
    .bind(account.as_uuid())
    .bind(opts.at)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    for (rental, plot, landlord) in ended {
        footprint.rentals_ended.push(EndedRental {
            rental_id: RentalId::from_uuid(rental),
            tenant: Some(account),
        });
        if let Some(landlord) = landlord.map(AccountId::from_uuid)
            && landlord != account
        {
            notice(
                tx,
                footprint,
                landlord,
                "rental_ended",
                json!({"rental_id": rental, "plot_id": plot, "reason": opts.reason}),
            )
            .await?;
        }
    }
    Ok(())
}

async fn clear_homes(tx: &mut Tx<'_>, plot: &PlotId) -> Result<Vec<AccountId>, DbError> {
    let cleared: Vec<Uuid> = sqlx::query_scalar(
        "update game.avatars set home_plot_id = null, housing = 'homeless'
         where home_plot_id = $1
         returning account_id",
    )
    .bind(plot.as_str())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(cleared.into_iter().map(AccountId::from_uuid).collect())
}

async fn close_businesses_on_plot(tx: &mut Tx<'_>, plot: &PlotId) -> Result<u64, DbError> {
    let done = sqlx::query(
        "update game.businesses set status = 'closed' where plot_id = $1 and status = 'open'",
    )
    .bind(plot.as_str())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected())
}

async fn forfeit(
    tx: &mut Tx<'_>,
    opts: &FreshStartOptions<'_>,
    out: &mut FreshStarted,
) -> Result<(), DbError> {
    let account = opts.account;
    let held = [
        LedgerAccount::Player(account),
        LedgerAccount::Escrow(account),
        LedgerAccount::Deposit(account),
    ];
    let balances = ledger::balances(tx, &held).await?;
    let mut lines = Vec::new();
    let mut total = 0_i64;
    for (ledger_account, balance) in held.into_iter().zip(balances) {
        if balance.centi() > 0 {
            lines.push((ledger_account, Coins::from_centi(-balance.centi())));
            total = total
                .checked_add(balance.centi())
                .ok_or_else(|| DbError::Constraint("amount".to_owned()))?;
        }
    }
    if total > 0 {
        lines.push((LedgerAccount::Burn, Coins::from_centi(total)));
        let tx_id = ledger::post(
            tx,
            LedgerKind::FreshStartForfeit,
            Some(opts.idem),
            None,
            None,
            None,
            &json!({"account_id": account.as_uuid(), "reason": opts.reason}),
            &lines,
        )
        .await?;
        out.forfeit_tx = Some(tx_id);
        out.forfeited = Coins::from_centi(total);
        out.footprint.posts.push(PostedLine {
            kind: LedgerKind::FreshStartForfeit,
            tx_id,
            lines,
        });
    }
    sqlx::query("update game.deposits set amount = 0 where account_id = $1")
        .bind(account.as_uuid())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(())
}
