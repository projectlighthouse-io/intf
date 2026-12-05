-- Passkeys (`passkeys`). Times are unix seconds. Deleting a user needs these
-- rows gone first (`Passkeys::delete_all`): no cascades.
CREATE TABLE passkeys (
    id BIGSERIAL PRIMARY KEY,
    -- Names the passkey in URLs and JSON (`db::Uuid<Passkey>`).
    public_id UUID NOT NULL UNIQUE,
    user_id BIGINT NOT NULL REFERENCES users (id),
    name TEXT NOT NULL,
    -- The WebAuthn credential id; one account per credential.
    credential_id BYTEA NOT NULL UNIQUE,
    -- The user's WebAuthn user handle (random, the same on all their passkeys).
    user_handle UUID NOT NULL,
    -- webauthn-rs `Passkey`: public key, algorithm, counter, backup flags.
    credential JSONB NOT NULL,
    last_used_at BIGINT,
    created_at BIGINT NOT NULL
);

CREATE INDEX passkeys_user ON passkeys (user_id);
