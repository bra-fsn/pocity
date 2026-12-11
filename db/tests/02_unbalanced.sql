-- Rolled back by make test-db-sql. Unbalanced posts raise unbalanced_tx (P0001).

do $t$
declare
  msg text;
  got_state text;
begin
  begin
    perform game.post_tx(
      'starter_grant',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array['player:00000000-0000-7000-8000-0000000000b1', 'system:mint'],
      array[10::bigint, -5::bigint]
    );
    raise exception 'unbalanced_not_rejected';
  exception
    when raise_exception then
      get stacked diagnostics msg = message_text, got_state = returned_sqlstate;
      if msg = 'unbalanced_not_rejected' then
        raise exception 'unbalanced: sum was accepted';
      end if;
      if msg <> 'unbalanced_tx' or got_state <> 'P0001' then
        raise exception 'unbalanced: sum got % %', got_state, msg;
      end if;
  end;

  begin
    perform game.post_tx(
      'starter_grant',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array['player:00000000-0000-7000-8000-0000000000b2', 'system:mint', 'system:burn'],
      array[10::bigint, -10::bigint]
    );
    raise exception 'unbalanced_not_rejected';
  exception
    when raise_exception then
      get stacked diagnostics msg = message_text, got_state = returned_sqlstate;
      if msg = 'unbalanced_not_rejected' then
        raise exception 'unbalanced: length mismatch was accepted';
      end if;
      if msg <> 'unbalanced_tx' or got_state <> 'P0001' then
        raise exception 'unbalanced: length got % %', got_state, msg;
      end if;
  end;

  begin
    perform game.post_tx(
      'starter_grant',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array['system:mint'],
      array[0::bigint]
    );
    raise exception 'unbalanced_not_rejected';
  exception
    when raise_exception then
      get stacked diagnostics msg = message_text, got_state = returned_sqlstate;
      if msg = 'unbalanced_not_rejected' then
        raise exception 'unbalanced: single entry was accepted';
      end if;
      if msg <> 'unbalanced_tx' or got_state <> 'P0001' then
        raise exception 'unbalanced: single got % %', got_state, msg;
      end if;
  end;
end
$t$;
