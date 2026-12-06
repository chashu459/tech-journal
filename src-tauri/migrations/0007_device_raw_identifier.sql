-- Migration 0007: preserve the raw hostname a device was registered
-- with, separately from its canonical identifier.
--
-- `devices.device_identifier` is the canonical identity (lowercase,
-- no trailing `.local`) used to match captured commands. The raw
-- value the machine reported — e.g. `MacBook.local` from `hostname`
-- — is kept in `raw_identifier` for display and troubleshooting.
-- Existing rows are backfilled with the identifier they already
-- have; re-registration normalises the identifier in place.
ALTER TABLE devices ADD COLUMN raw_identifier TEXT;
UPDATE devices SET raw_identifier = device_identifier WHERE raw_identifier IS NULL;
