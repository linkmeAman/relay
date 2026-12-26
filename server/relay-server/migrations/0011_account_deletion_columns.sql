-- ADR-062; BE-040, BE-041. Run with the server stopped.
SET LOCAL lock_timeout = '5s';

ALTER TABLE users ALTER COLUMN email DROP NOT NULL,
    ALTER COLUMN password_hash DROP NOT NULL;
UPDATE users
SET email = NULL, password_hash = NULL, email_verified_at = NULL,
    handle = replace(id::text, '-', '')
WHERE deleted_at IS NOT NULL;
ALTER TABLE users ADD CONSTRAINT users_deleted_credentials_check CHECK (
    (deleted_at IS NULL AND email IS NOT NULL AND password_hash IS NOT NULL) OR
    (deleted_at IS NOT NULL AND email IS NULL AND password_hash IS NULL)
);

ALTER TABLE messages ALTER COLUMN sender_device_id DROP NOT NULL;
ALTER TABLE messages ADD CONSTRAINT messages_parked_device_check
    CHECK (sender_device_id IS NOT NULL OR parked_at IS NOT NULL);
