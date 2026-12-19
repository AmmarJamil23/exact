# Recipe: sign in with OAuth

The `@exact/oauth` declaration lists `signIn` and `refresh`. On the web,
iOS, Android, macOS and Linux, both fail the target check with
`manifest-grant-scope-owed`. A standard package cannot yet scope its
`net.fetch` grant to an issuer. The package plan is in LLP 1209.003 D1.
The Exact 2 `oauth()` helper is absent from the declaration.

For an app that signs in to its own service, use the
[built-in account operations](../../../../docs/site/pages/sign-in.md)
(LLP 1172.009 E5).

- **iOS** uses OAuth with PKCE in the account collection build. The
  host keeps the token in the Keychain and fills the declared
  `Authorization` header when sending the request.
- **Web** uses a same-origin cookie session through `auth.web`.
  For a popup that returns a callback URL, the web also supports
  [`openAuthSession`](../../../../modules/PACKAGES.md#exactauth-session).
- **Linux** requires an account collection. The only permitted profile
  request is `GET /api/me` at the issuer with the declared bearer token.
- **Android and macOS** refuse account reads.

For provider credentials on the web, see [Sign in with Apple and Google](sign-in.md).
