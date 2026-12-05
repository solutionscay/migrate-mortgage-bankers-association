-- 0005: I5 print pages (D-18, D-44). The place printed on school certificates ("San Juan, Puerto Rico, 30 de junio
-- de 2026") becomes a setting; the source layouts hard-coded it (MBS layouts 47, 100, 109, 119).
BEGIN;

INSERT OR IGNORE INTO app_settings (key, value, description)
VALUES ('org.city', 'San Juan, Puerto Rico', 'Place printed on certificates (D-18)');

COMMIT;
