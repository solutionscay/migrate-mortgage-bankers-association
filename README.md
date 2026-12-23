# migrate-mortgage-bankers-association

A demo of migrating a three-file FileMaker back office for a mortgage bankers association to one web app. The files are MBA (conventions and events), MBS (a school) and MBS_SendMail (bulk e-mail). All data in the demo is synthetic.

The repo holds the full migration plan, the clickable design pages and the app, built in increments.

![Registro page (UI-06)](design/screenshots/registro.png)

## How it was made

The plan was written with the [migrate-filemaker](https://github.com/solutionscay/migrate-filemaker) skill, run by agents in Skiff. The skill takes FileMaker's Database Design Report (DDR) apart into one text file per object, reads every object, and writes the plan from what the objects say.

The run:

- 3 FileMaker files with a DDR (FileMaker 26.0.3, exported 2026-11-13).
- 806 objects: 212 scripts, 181 layouts, 43 tables, 75 table occurrences, 57 relationships, 24 custom functions, 36 value lists, 111 custom menus and more.
- All six skill steps done, including the audit of the plan against the objects.

## Migration plan

### 00 Application summary

Inventory of the 3 files: object counts per file and kind, how the files reference each other, and a fourth file (`sci_admin`) that is outside the export.
[migration/00_app_summary.md](migration/00_app_summary.md)

### 01 Discovery answers

Owner questions on scope, users, data, integrations and secrets, each with the answer or the default assumed. The operator answered the scope questions for a demo build.
[migration/01_discovery_answers.md](migration/01_discovery_answers.md)

### 02 Recommendations

The target stack, checked against the constraints: Rust axum + askama + rusqlite, HTMX and SQLite, on the server base of [migrate-karbonfm](https://github.com/solutionscay/migrate-karbonfm) without Tauri. Ruby on Rails is the rejected alternative.
[migration/02_recommendations.md](migration/02_recommendations.md)

### 03 Migration plan

Scope, two milestones (M1, M2), the build gate, five increments (I1 to I5), tests and rollback.
[migration/03_migration_plan.md](migration/03_migration_plan.md)

### 04 Database schema

SQLite schema for the three modules in one database: 41 tables and 11 views. Money is stored as integer cents.
[migration/04_database_schema.sql](migration/04_database_schema.sql) · [appendix](migration/04_database_schema_appendix.md)

### 05 API design

The server-rendered routes (151), the operations behind them, the 72 print pages, and the one outbound integration (Resend, with an outbox mock when no key is set).
[migration/05_api_design.md](migration/05_api_design.md) · [appendix](migration/05_api_design_appendix.md)

### 06 UI specification

The screens (UI-01 to UI-35) mapped from the 181 FileMaker layouts, with the layouts that are merged or retired. The UI text stays in Spanish.
[migration/06_ui_spec.md](migration/06_ui_spec.md) · [appendix](migration/06_ui_spec_appendix.md)

### 07 Business logic

88 business rules and 62 operations recovered from the objects, each citing its object files. 9 of the rules come from the printed student regulations; they wait for a decision and have no tests yet.
[migration/07_business_logic.md](migration/07_business_logic.md) · [appendix](migration/07_business_logic_appendix.md)

### 08 Auth and roles

Local sign-in with argon2id passwords, two roles (admin and staff), and 14 access policies (AP-01 to AP-14) with their tests.
[migration/08_auth_roles.md](migration/08_auth_roles.md) · [appendix](migration/08_auth_roles_appendix.md)

### 09 Audit

A second reader checked the 84 rules that cite an object against the object files on 2026-12-22. 7 were wrong (8.3%) and are fixed. The audit also lists 119 gaps, by the part of the plan that they affect, and 27 corrections that other documents still need. It replaces the audit of 2026-11-21.
[migration/09_audit.md](migration/09_audit.md)

### Object files and explorer tables

[migration/objects/](migration/objects/) has one text file per FileMaker object, and [migration/explorers/](migration/explorers/) has tables that describe those objects. The explorer tables were made again on 2026-12-22, so the plan was not written from these versions; the business logic (07) and the audit (09) were checked against the object files after that. The plan cites both folders. They are published redacted: placeholders such as `<person-1>` and `user_1` replace people's names, the account name, the mail login, the licence key and contact details. The raw DDR is not in this repo.

## Build plan

The plan splits the work into two milestones and five increments. Each one has an epic issue; the issues track progress.

| Id | Epic | What it delivers |
|---|---|---|
| M1 | [#1 Design milestone](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/1) | Static HTML design pages: a component gallery and a page for every kept screen (UI-01 to UI-35), on synthetic data. |
| M2 | [#2 Promo video milestone](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/2) | A promo video series that follows the build. It is not part of this repo. |
| I1 | [#3 Foundation](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/3) | The server runs, a user signs in, the seed tool fills a database. |
| I2 | [#4 Convention](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/4) | People, events, plans, registrations, payments, sponsors, billing, door check-in. |
| I3 | [#5 School](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/5) | Students, affiliates, courses, enrollments, grades, certifications. |
| I4 | [#6 Bulk e-mail](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/6) | Batches to enrolled students, templates, outbox, Resend adapter. |
| I5 | [#7 Print, reports and exports](https://github.com/solutionscay/migrate-mortgage-bankers-association/issues/7) | Every print document, the admin reports and the CSV exports. |

A build gate (G-BUILD) sits between M2 and I1: the build starts after the operator approves the design and the first video. I2 and I3 both depend on I1. I4 depends on I3. I5 depends on I2 and I3.

## Run it

The app is one Rust binary (axum, askama, rusqlite) and one SQLite file. You need the Rust toolchain; `app/rust-toolchain.toml` pins the version.

```sh
cd app
cargo build --release
./target/release/mba-seed --db data/mba.db      # synthetic data; --seed N, --force to replace the file
MBA_DB=data/mba.db ./target/release/mba-server  # listens on http://127.0.0.1:8080
```

Open http://127.0.0.1:8080 and sign in. All demo accounts use the password `demo-demo-demo`. The data is synthetic.

| Username | Role | Name |
|---|---|---|
| `mvega` | ROLE-ADMIN | Marisol Vega Ortiz |
| `inieves` | ROLE-ADMIN | Ivelisse Nieves Arroyo |
| `equintana` | ROLE-STAFF | Edwin Quintana Roldán |
| `admin.demo` | ROLE-ADMIN | Administración Demo |
| `staff.demo` | ROLE-STAFF | Personal Demo |

Settings come from the environment:

- `MBA_BIND`: the listen address. Default `127.0.0.1:8080`.
- `MBA_DB`: the database file. Default `data/mba.db`.
- `MBA_DATA_DIR`: where uploads go (under `files/`). Default: the folder of the database.
- `MBA_SECURE_COOKIE=1`: adds `Secure` to the session cookie. Set it behind HTTPS. It is off by default because the demo runs on plain `http://127.0.0.1`.
- `RESEND_API_KEY`: for the bulk e-mail module (I4). Unset means mail stays in the outbox.

The same `--seed` always gives the same database. `cargo test` runs the checks.

## Design

Static HTML design pages: a component gallery and a page for each of the 35 kept screens. Open [design/index.html](design/index.html) or [design/components.html](design/components.html) in a browser straight from disk. The pages need no network access. See [design/README.md](design/README.md) for the page table and the state hooks.

Visual direction: three-level navigation (module in the top bar, section in the nav bar, record tab on the page), IBM Plex Sans on a warm stone canvas, teal as the one accent, and per-field autosave states.

| Registro (UI-06), saving | Convención (UI-09) |
|---|---|
| ![Registro, saving](design/screenshots/registro-guardando.png) | ![Convencion](design/screenshots/convencion.png) |
| **Estudiante (UI-15)** | **Envío de correos (UI-26)** |
| ![Estudiante](design/screenshots/estudiante.png) | ![Correos](design/screenshots/correos.png) |

The three navigation levels in the component gallery:

![Navigation levels](design/screenshots/components-niveles.png)

## Key decisions

- **Platform:** one web app with one SQLite database for all three modules. Rust axum + askama + rusqlite, SSR with HTMX, a small vanilla JS file. The app has no SPA and no JSON API.
- **Editing:** per-field autosave on the record pages.
- **Data:** no FileMaker data is migrated. A seed tool creates synthetic data.
- **Money:** stored as integer cents.
- **Users:** local username and password, two roles. FileMaker accounts are not mapped.
- **E-mail:** sent through Resend. With no API key set, mail goes to an outbox table.
- **Secrets:** no SMTP host, password or licence key from the source goes into the code, config or seed.
