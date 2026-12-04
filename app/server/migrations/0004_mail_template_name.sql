-- 0004: I4 bulk e-mail (UI-26, UI-31; D-20).
-- * mail_templates.name: the label staff pick a template by (UI-26 Plantilla, UI-31 list). The source had one fixed
--   template and no name (D-20: the user picks a template per batch). Existing rows take their subject.
-- * mail_batches.source_label: where the batch came from, written once by OP-MAIL-01 ("Suscripción de Préstamos FHA,
--   14 de septiembre de 2026"). Display only; the recipients are the e-mail rows (BR-MAIL-07).
-- No secret gets a column (D-05, AP-13). v_mail_batch_counts stays as 0001 made it (BR-MAIL-05).
BEGIN;

ALTER TABLE mail_templates ADD COLUMN name TEXT;
UPDATE mail_templates SET name = subject WHERE name IS NULL;
ALTER TABLE mail_batches ADD COLUMN source_label TEXT;

COMMIT;
