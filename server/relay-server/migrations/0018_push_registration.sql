SET LOCAL lock_timeout = '5s';

ALTER TABLE devices
    ADD COLUMN push_address_type text,
    ADD COLUMN push_registered_at timestamptz,
    ADD COLUMN push_address_digest bytea;

-- Older servers clear only provider and token when revoking a device.
CREATE UNIQUE INDEX devices_push_address_digest_idx
    ON devices (push_provider, push_address_digest)
    WHERE push_provider IS NOT NULL AND push_token IS NOT NULL AND push_address_digest IS NOT NULL;
