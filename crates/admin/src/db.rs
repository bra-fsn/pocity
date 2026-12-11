//! SQL for the console, in [`terra_db::admin`]. Plot, account and ledger lifecycle
//! routines live in [`terra_db::lifecycle`].

pub(crate) use terra_db::admin::*;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use sqlx::postgres::PgPoolOptions;
    use terra_db::admin::testing as fx;
    use uuid::Uuid;

    use super::*;

    async fn pool() -> sqlx::PgPool {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .expect("postgres")
    }

    #[tokio::test]
    #[ignore = "needs DATABASE_URL and the admin migration"]
    async fn preview_rolls_back_the_adjustment() {
        let pool = pool().await;
        let id = Uuid::now_v7();
        let email = format!("preview-{id}@example.test");
        let mut tx = pool.begin().await.unwrap();
        fx::seed_account(&mut tx, id, &email, "Preview")
            .await
            .unwrap();
        adjust_balance(&mut tx, id, 500, "test", "preview must not commit", None)
            .await
            .unwrap();
        let balance = fx::wallet_row_in(&mut tx, id).await.unwrap();
        assert_eq!(balance, Some(500));
        tx.rollback().await.unwrap();
        assert!(!fx::account_exists(&pool, id).await.unwrap());
        let audit = fx::audit_count(&pool, &id.to_string()).await.unwrap();
        assert_eq!(audit, 0);
    }

    #[tokio::test]
    #[ignore = "needs DATABASE_URL and the admin migration"]
    async fn commit_adjusts_balance_and_writes_audit() {
        let pool = pool().await;
        let id = Uuid::now_v7();
        let email = format!("commit-{id}@example.test");
        fx::seed_account_committed(&pool, id, &email, "Commit")
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        let outcome = adjust_balance(&mut tx, id, 500, "test", "integration credit", None)
            .await
            .unwrap();
        let audit_id = Uuid::now_v7();
        insert_audit(
            &mut tx,
            &AuditInsert {
                id: audit_id,
                admin: String::from("test"),
                action: String::from("player.adjust_balance"),
                target_kind: String::from("account"),
                target_id: id.to_string(),
                reason: String::from("integration credit"),
                request: serde_json::json!({"idempotency_key": audit_id.to_string(), "amount_centi": 500}),
                result: outcome.result.clone(),
                ip: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let balance = wallet_balance(&pool, id).await.unwrap();
        assert_eq!(balance, 500);
        let kind = fx::ledger_kind(&pool, tx_of(&outcome)).await.unwrap();
        assert_eq!(kind, "admin_adjustment");
        let stored = audit_one(&pool, audit_id).await.unwrap();
        assert_eq!(
            stored.get("action").and_then(|value| value.as_str()),
            Some("player.adjust_balance")
        );
    }

    async fn account(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, name: &str) -> Uuid {
        let id = Uuid::now_v7();
        fx::seed_account(tx, id, &format!("{id}@admin-test.test"), name)
            .await
            .unwrap();
        id
    }

    fn tx_of(outcome: &Outcome) -> Uuid {
        outcome
            .result
            .get("tx_id")
            .and_then(|value| value.as_str())
            .unwrap()
            .parse()
            .unwrap()
    }

    #[tokio::test]
    #[ignore = "needs DATABASE_URL and the migrations"]
    async fn refund_is_once_only_player_bound_and_reports_the_burn() {
        let pool = pool().await;
        let mut tx = pool.begin().await.unwrap();
        let player = account(&mut tx, "Refunded").await;
        let stranger = account(&mut tx, "Stranger").await;
        let credit = adjust_balance(&mut tx, player, 500, "test", "credit", Some(Uuid::now_v7()))
            .await
            .unwrap();
        assert_eq!(credit.supply.minted_centi(), 500);
        let original = tx_of(&credit);

        // A refund must involve the player in the URL.
        let wrong = refund_tx(&mut tx, stranger, original, "test", "wrong player").await;
        assert!(matches!(wrong, Err(AdminError::Validation(_))));

        let first = refund_tx(&mut tx, player, original, "test", "undo")
            .await
            .unwrap();
        assert_eq!(first.result["burned_centi"], 500);
        assert_eq!(first.result["minted_centi"], 0);
        assert_eq!(first.supply.burned_centi(), 500);
        assert_eq!(wallet_in(&mut tx, player).await, 0);

        // Refunding it again, or refunding the refund, is refused.
        let again = refund_tx(&mut tx, player, original, "test", "again").await;
        assert!(matches!(again, Err(AdminError::Conflict)));
        let chain = refund_tx(&mut tx, player, tx_of(&first), "test", "chain").await;
        assert!(matches!(chain, Err(AdminError::Validation(_))));
    }

    async fn wallet_in(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, who: Uuid) -> i64 {
        fx::wallet_in(tx, who).await.unwrap()
    }

    async fn ver_of(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: Uuid) -> i32 {
        fx::session_ver_in(tx, id).await.unwrap()
    }

    #[tokio::test]
    #[ignore = "needs DATABASE_URL and the migrations"]
    async fn suspend_bumps_session_ver_and_unsuspend_does_not() {
        let pool = pool().await;
        let mut tx = pool.begin().await.unwrap();
        let id = account(&mut tx, "Suspended").await;
        let before = ver_of(&mut tx, id).await;
        set_account_status(&mut tx, id, "suspended").await.unwrap();
        assert_eq!(ver_of(&mut tx, id).await, before + 1);
        set_account_status(&mut tx, id, "active").await.unwrap();
        assert_eq!(ver_of(&mut tx, id).await, before + 1);
    }

    #[tokio::test]
    #[ignore = "needs DATABASE_URL, the migrations and db/tests/fixtures/registry_min.sql"]
    async fn return_and_erase_use_the_shared_lifecycle() {
        let pool = pool().await;
        let mut tx = pool.begin().await.unwrap();
        let owner = account(&mut tx, "Owner").await;
        adjust_balance(&mut tx, owner, 900, "test", "fund", Some(Uuid::now_v7()))
            .await
            .unwrap();
        for plot in ["w9000001", "w9000002"] {
            fx::seed_holding(&mut tx, plot, owner).await.unwrap();
        }
        let mortgage = Uuid::now_v7();
        fx::seed_mortgage(&mut tx, mortgage, owner, "w9000001")
            .await
            .unwrap();

        // Return one plot: the event is city.<id>.event, the mortgage is closed.
        let returned = return_plot(&mut tx, "w9000001", "test", "return")
            .await
            .unwrap();
        let subjects: Vec<_> = returned.events.iter().map(|e| e.subject.clone()).collect();
        assert!(
            subjects.contains(&String::from("city.1000001.event")),
            "{subjects:?}"
        );
        assert!(subjects.iter().all(|s| !s.starts_with("player.plot.")));
        let status = fx::mortgage_status(&mut tx, mortgage).await.unwrap();
        assert_eq!(status, "defaulted");

        // Erase: remaining plot and the wallet go, the account is anonymised.
        let erased = erase_account(&mut tx, owner, "test", "gdpr", Uuid::now_v7())
            .await
            .unwrap();
        assert_eq!(erased.result["plots_returned"], 1);
        assert_eq!(erased.result["forfeited_centi"], 900);
        assert_eq!(erased.supply.burned_centi(), 900);
        assert_eq!(wallet_in(&mut tx, owner).await, 0);
        let left = fx::holdings_owned(&mut tx, owner).await.unwrap();
        assert_eq!(left, 0);
    }
}
