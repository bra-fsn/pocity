# 24b — Server texts: magic-link mail, all 7 locales

For the API owner of `crates/api/src/auth/mail.rs` (T24 does not own it). Same
shape as the existing `text()` function: `(subject, body)`, with `{minutes}`
and `{link}` filled in. `en` and `hu` are the strings already in the file.
Unknown locales fall back to `en`. Bodies end with a newline.

The word-list proposals are in `config/names.<locale>.patch.yaml` (de, es, fr, pt, ja), for the T03 owner to merge under `words:` in `config/names.yaml`.

| locale | subject | body |
|---|---|---|
| en | Your Terrastead sign-in link | Open this link to sign in. It expires in {minutes} minutes and works once:\n{link}\n\nIf you did not ask for this, ignore this message.\n |
| hu | Terrastead belépési link | A belépéshez nyisd meg ezt a linket. {minutes} percig érvényes, és csak egyszer használható:\n{link}\n\nHa nem te kérted, hagyd figyelmen kívül.\n |
| de | Dein Terrastead-Anmeldelink | Öffne diesen Link, um dich anzumelden. Er ist {minutes} Minuten gültig und funktioniert nur einmal:\n{link}\n\nWenn du das nicht angefordert hast, ignoriere diese Nachricht.\n |
| es | Tu enlace de acceso a Terrastead | Abre este enlace para iniciar sesión. Caduca en {minutes} minutos y solo funciona una vez:\n{link}\n\nSi no lo has pedido tú, ignora este mensaje.\n |
| fr | Ton lien de connexion Terrastead | Ouvre ce lien pour te connecter. Il expire dans {minutes} minutes et ne fonctionne qu'une seule fois :\n{link}\n\nSi tu n'es pas à l'origine de cette demande, ignore ce message.\n |
| pt | Seu link de acesso ao Terrastead | Abra este link para entrar. Ele expira em {minutes} minutos e só funciona uma vez:\n{link}\n\nSe você não pediu isso, ignore esta mensagem.\n |
| ja | Terrasteadのログインリンク | ログインするには、このリンクを開いてください。有効期限は{minutes}分で、1回だけ使えます:\n{link}\n\n心当たりがない場合は、このメッセージを無視してください。\n |

Rust sketch (match on the base tag of `locale`):

```rust
match locale.split(['-', '_']).next().unwrap_or("en") {
    "hu" => (/* hu row */), "de" => (/* de row */), "es" => (/* es row */),
    "fr" => (/* fr row */), "pt" => (/* pt row */), "ja" => (/* ja row */),
    _ => (/* en row */),
}
```
