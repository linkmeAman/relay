-- Partial unique index on verified, nondeleted handles (ADR-050; BE-040, BE-041).
-- Locks `users` against concurrent writers, audits incompatible historical data,
-- creates `users_handle_verified_uidx`, and drops the global `users_handle_key`.

LOCK TABLE users IN ACCESS EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM pg_constraint c
        JOIN pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = ANY (c.confkey)
        WHERE c.confrelid = 'users'::regclass
          AND c.contype = 'f'
          AND a.attname <> 'id'
    ) THEN
        RAISE EXCEPTION 'cannot drop global handle uniqueness: foreign key references non-id column on users';
    END IF;

    IF EXISTS (
        SELECT 1
        FROM users
        WHERE email_verified_at IS NOT NULL
          AND deleted_at IS NULL
        GROUP BY handle
        HAVING count(*) > 1
    ) THEN
        RAISE EXCEPTION 'cannot create partial handle index: duplicate verified nondeleted handles exist';
    END IF;
END $$;

CREATE UNIQUE INDEX users_handle_verified_uidx
    ON users (handle)
    WHERE email_verified_at IS NOT NULL AND deleted_at IS NULL;

ALTER TABLE users DROP CONSTRAINT users_handle_key;
