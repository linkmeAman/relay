-- Retention index for `email_codes` pruning (ADR-034; BE-040, BE-041, BE-048).
CREATE INDEX email_codes_created_idx ON email_codes (created_at);
