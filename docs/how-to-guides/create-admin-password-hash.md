# Create an admin password hash

Admin operators are listed in the `ADMIN_USERS` environment variable as
`name:argon2id-hash`. The hash is argon2id with m=65536 KiB, t=3, p=1; the
process refuses a weaker one at startup. Full details (rotation, lockout,
IP allowlist) are in [crates/admin/README.md](../../crates/admin/README.md).

1. Hash the password. The command reads stdin and prints a PHC string:

   ```bash
   printf '%s' 'a long passphrase' | terra-admin hash-password
   ```

2. Put the result in `.env`. Write the value in single quotes, because the
   hash contains `$` and compose and the shell would treat it as variables.
   Separate several operators with `;`; names cannot contain `:`.

   ```
   ADMIN_USERS='ada:$argon2id$v=19$m=65536,t=3,p=1$...'
   ```

3. Restart `terra-admin`.

The hash in `.env.example` is for local development only.
