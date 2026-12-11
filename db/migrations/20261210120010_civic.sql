-- Councils, proposals, and elections.

create table game.council_members (
  city_id bigint not null,
  account_id uuid not null references game.accounts (account_id),
  since timestamptz not null,
  missed_votes smallint not null default 0,
  created_at timestamptz not null default now(),
  primary key (city_id, account_id)
);

create index council_members_account_idx on game.council_members (account_id);

create table game.proposals (
  proposal_id uuid primary key,
  city_id bigint not null,
  proposer uuid not null references game.accounts (account_id),
  lever text not null,
  value jsonb not null,
  status text not null default 'open',
  opens_at timestamptz not null,
  closes_at timestamptz not null,
  created_at timestamptz not null default now(),
  constraint proposals_lever_chk check (lever in (
    'property_tax_rate', 'sales_tax_rate', 'zoning', 'inactivity_n', 'budget'
  )),
  constraint proposals_status_chk check (status in ('open', 'passed', 'rejected'))
);

create index proposals_city_status_idx on game.proposals (city_id, status);
create index proposals_open_closes_idx on game.proposals (closes_at) where status = 'open';
create index proposals_proposer_idx on game.proposals (proposer);

create table game.votes (
  proposal_id uuid not null references game.proposals (proposal_id),
  account_id uuid not null references game.accounts (account_id),
  yes boolean not null,
  created_at timestamptz not null default now(),
  primary key (proposal_id, account_id)
);

create index votes_account_idx on game.votes (account_id);

create table game.elections (
  election_id uuid primary key,
  city_id bigint not null,
  phase text not null,
  notice_at timestamptz not null,
  candidacy_at timestamptz not null,
  voting_at timestamptz not null,
  closes_at timestamptz not null,
  created_at timestamptz not null default now(),
  constraint elections_phase_chk check (phase in ('notice', 'candidacy', 'voting', 'closed'))
);

create index elections_city_phase_idx on game.elections (city_id, phase);

create table game.candidates (
  election_id uuid not null references game.elections (election_id),
  account_id uuid not null references game.accounts (account_id),
  created_at timestamptz not null default now(),
  primary key (election_id, account_id)
);

create index candidates_account_idx on game.candidates (account_id);

create table game.ballots (
  election_id uuid not null references game.elections (election_id),
  voter uuid not null references game.accounts (account_id),
  candidate uuid not null,
  created_at timestamptz not null default now(),
  primary key (election_id, voter),
  constraint ballots_candidate_fkey
    foreign key (election_id, candidate)
    references game.candidates (election_id, account_id)
);

create index ballots_candidate_idx on game.ballots (election_id, candidate);
