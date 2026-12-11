-- Where /auth/callback sends the browser after sign-in. The API only stores
-- values from its own allowlist (`/`, `/business/`, `/?...`).
alter table game.login_tokens add column next text;
