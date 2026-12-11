-- Idempotency keys belong to an account, and bind to one request.
--
-- Before: `key` alone was the primary key, so two accounts sharing a key
-- collided, a reused key was not tied to its body, and a request still running
-- left no trace. Now the key is unique per account, a `pending` row marks a
-- request in flight, and `body_hash` (sha-256 of method, path and body) lets a
-- reused key with another body be refused.

alter table game.idempotency drop constraint idempotency_pkey;
alter table game.idempotency add primary key (account_id, key);

alter table game.idempotency
  add column state text not null default 'done'
    check (state in ('pending', 'done')),
  add column body_hash bytea;

comment on column game.idempotency.state is
  'pending while the request runs; done once the response is stored.';
comment on column game.idempotency.body_hash is
  'sha-256 over method, path and body of the first request; null for rows written before this column existed.';
