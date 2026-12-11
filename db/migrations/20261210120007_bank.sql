-- Mortgages and savings deposits.
-- The deposit balance mirrors ledger account deposit:<account_id>.

create table game.mortgages (
  mortgage_id uuid primary key,
  account_id uuid not null references game.accounts (account_id),
  plot_id text not null,
  principal bigint not null,
  balance bigint not null,
  apr double precision not null,
  payment_per_day bigint not null,
  status text not null default 'active',
  missed_days smallint not null default 0,
  created_at timestamptz not null default now(),
  constraint mortgages_status_chk check (status in ('active', 'repaid', 'defaulted'))
);

create index mortgages_account_idx on game.mortgages (account_id);
create index mortgages_plot_idx on game.mortgages (plot_id);
create index mortgages_active_idx on game.mortgages (account_id) where status = 'active';

create table game.deposits (
  account_id uuid primary key references game.accounts (account_id),
  amount bigint not null default 0,
  apr double precision not null,
  created_at timestamptz not null default now()
);
