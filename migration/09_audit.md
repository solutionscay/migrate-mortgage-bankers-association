# Plan Audit (Step 6)

Date: 2026-12-22. Reader: a second agent that did not write `07_business_logic.md`. This audit replaces the one of 2026-11-21; see "The audit of 2026-11-21".

Scope: the demo build. Gaps that matter only for production are listed as "out of scope (demo)".

## Summary

| Measure | Value |
|---|---|
| Rules in `07` | 88 (79 old, 9 from the student regulations) |
| Rules checked against their object files | 84 |
| Rules with no object to check (product decisions) | 4: BR-AUTH-01, BR-AUTH-03, BR-SYS-03, BR-SYS-04 |
| **Wrong, and fixed** | **7** |
| **Error rate** | **7 / 84 = 8.3%** |
| Right, but a fact was missing (note added) | 5 |
| Right, no change | 72 |
| Appendix rows checked | 93: all 53 tier1 rows and a sample of 40 others. 5 wrong, all tier1, all fixed |
| Gaps | 119 entries (see "Count by plan area") |
| Open corrections in other documents | 27 |

Nothing in this list stops the demo. The app stays as built.

## Method

- **Order.** The rules came first, before any report of the other agents. Only the object files count as evidence; `07`, the explorer tables and the old audit do not.
- **Each rule.** Read the cited files. Find where each variable is set. Read the scripts that a wrapper calls, with their parameters. Search `objects/` for the caller. Check the cascade flags of each relationship that the rule names.
- **Rules marked as changed.** The source side was checked in the objects. The statement about the app was checked in `app/` for the rules that this audit changed and for a selection of the others. The code was read; the app and its tests were not run.
- **Wrong** means that an object contradicts a statement of the rule about the source, or that the rule gives target behavior as if the source had it. **Completed** means that the rule is right but left out a fact.
- **Appendix.** The sample is random (seed 20261222): 14 scripts, 16 fields, 3 functions, 2 layouts, 3 menus, 2 file triggers.

## Result for each rule

"Decision" means that the rule has no object behind it. Numbers with # are field ids in the table that is named.

| Rule | Result | What the objects show |
|---|---|---|
| BR-REG-01 | ok | Scripts 41 and 42, layout 33: one pick, active events that have an item. |
| BR-REG-02 | ok | Scripts 44 and 45, all steps: confirm, delete found items, create from the active plan items. |
| BR-REG-03 | **wrong, fixed** | See fix A-01. |
| BR-REG-04 | ok | `registration` #14 and relationships 5, 10, 14, 28. |
| BR-REG-05 | ok | `registration_items` #15, #16, #54. |
| BR-REG-06 | ok | Script 37 and `registration_items` #29. |
| BR-REG-07 | ok | `registration` #47, #49, #50: the test is a count of exactly 1. |
| BR-REG-08 | ok | `registration` #19, #29. |
| BR-REG-09 | ok | Layout 29 key 107 deletes a payment. Cascades of relationships 4, 5, 7 are on. |
| BR-REG-10 | ok | `registration` #16, value lists 2 and 8. |
| BR-REG-11 | ok | `registration_guests` #3: no script or layout sets it. |
| BR-EVT-01 | ok | `events` #15 and `event_items` #15. |
| BR-EVT-02 | ok | `events` #17, #18 and script 41. |
| BR-EVT-03 | ok | `event_items` #22. |
| BR-EVT-04 | completed | The rule is right; field #13 (sum of the item prices) was not in the citation. |
| BR-EVT-05 | ok | `packages` #13 and `package_items` #18. |
| BR-EVT-06 | **wrong, fixed** | See fix A-02. |
| BR-EVT-07 | ok | `package_items` #14, #17: both replace the value. |
| BR-SPN-01 | ok | `sponsor` table, value list and `events` #29-#31. |
| BR-SPN-02 | **wrong, fixed** | See fix A-03. |
| BR-PPL-01 | ok | `people` #24, #25. |
| BR-PPL-02 | ok | Relationship 1: both cascade flags are off. Menu 36 keeps Delete Record. |
| BR-AFF-01 | ok | `students` #63 and value list 17. |
| BR-AFF-02 | ok | Relationship 1: no cascade. |
| BR-STU-01 | ok | Scripts 33, 34 (steps 4-15), 35; started by menu 41. |
| BR-STU-02 | ok | `students` #35 and relationship 17. #12 has no formula in the DDR. |
| BR-STU-03 | ok | Scripts 20, 21, 167. Steps 52-60 of 167 are disabled. |
| BR-STU-04 | ok | `students` #34. |
| BR-STU-05 | ok | `students` #23, #24: 6 repetitions. |
| BR-STU-06 | ok | `students` #49-#51, #67, #68 and the function `FMDate`. |
| BR-STU-07 | ok | Cascades of relationships 2, 18, 25, 30 are on. |
| BR-CRS-01 | ok | `isCourse_valid`, `is_active` of the calendar tables, relationships 5, 20, 32, value lists 7, 11, 14. |
| BR-CRS-02 | ok | `calendar_course` #12, #19, #20 and script 52. |
| BR-CRS-03 | ok | #16-#18 of the three calendar tables. The counts take every status. |
| BR-CRS-04 | ok | `short_courses` #35-#37. |
| BR-CRS-05 | ok | Script 164 gets 0 from layouts 57, 60, 64. Key 16 of layout 58 deletes a class date. The old audit had this wrong; the corrected rule is right. |
| BR-CRS-06 | ok | `calendar_course_dates` #14 and `enrollments_course` #90, #92. |
| BR-CRS-07 | ok | Layout 84: the price includes a manual; another one costs $75.00. |
| BR-CRS-08 | ok | Layout 84: 9 sessions of 3 hours, 27 hours, 6 credits for brokers. |
| BR-ENR-01 | completed | The rule is right. Added: the source fills the price before a date is picked. |
| BR-ENR-02 | ok | Balance fields of the three enrollment tables. |
| BR-ENR-03 | ok | `enrollments_course` #57, #124. |
| BR-ENR-04 | ok | `enrollments_course` #28, `students` #65, `student_certifications` average grade. |
| BR-ENR-05 | ok | `enrollments_course` #82: above 69. |
| BR-ENR-06 | ok | Script 128: update, match on `id`, auto-enter on, no new records. |
| BR-ENR-07 | ok | Script 127: 14 fields, creates an e-mail. |
| BR-ENR-08 | ok | Script 165 steps 1-10, menus 49 and 27, menu sets 5, 6, 7. |
| BR-ENR-09 | ok | `enrollments_course` #35. |
| BR-ENR-10 | ok | Layout 84: exams, work, "sobre 70%", 1 absence, Incompleto. |
| BR-ENR-11 | ok | Layout 84: 2 late arrivals of 15 minutes or more. |
| BR-ENR-12 | ok | Layout 84: 10 points for each absence. |
| BR-ENR-13 | ok | Layout 84: 10 years. |
| BR-ENR-14 | ok | Layout 84: 30 days after the last class day. |
| BR-ENR-15 | ok | Layout 84: consent is inferred when the company paid. |
| BR-CRT-01 | ok | `certification_requirements` #16, #18. |
| BR-CRT-02 | ok | `student_certifications` #21, #22, #24, #37, #38 and relationships 27, 28. |
| BR-CRT-03 | ok | `student_certifications` #28, #30, #31. |
| BR-CRT-04 | ok | `student_certifications` #25, #26 and script 48. |
| BR-CRT-05 | ok | Layout 84: the diagnostic exams do not replace the course. |
| BR-MAIL-01 | completed | The rule is right. Added: the source sends the batch title as the subject. |
| BR-MAIL-02 | ok | Script 1 and `emails` #5. |
| BR-MAIL-03 | ok | `emails` #4: the live formula has the full tokens. |
| BR-MAIL-04 | ok | Script 8. |
| BR-MAIL-05 | ok | `batches` #14, #16, #17, #22. |
| BR-MAIL-06 | ok | Script 18. |
| BR-MAIL-07 | ok | Script 173: the three queries do not test the status. Layouts 57, 60, 64 pass ce, s, cc. |
| BR-MAIL-08 | ok | Scripts 8-12: the plug-in that the target replaces. |
| BR-MAIL-09 | ok | `profiles` #1. |
| BR-RPT-01 | ok | Scripts 60 and 61, started from the event layouts 35 and 98. |
| BR-RPT-02 | ok | Scripts 121, 123, 124 (activo, baja) and 140 (no status). |
| BR-RPT-03 | ok | Functions 7 and 14, layouts 74 and 79. |
| BR-RPT-04 | **wrong, fixed** | See fix A-04. |
| BR-RPT-05 | completed | The rule is right. Added: the average is a letter; a repeated course lists each semester. |
| BR-RPT-06 | **wrong, fixed** | See fix A-05. |
| BR-RPT-07 | ok | Scripts 92, 94, 97; 93, 95 and 146 have no caller. |
| BR-RPT-08 | ok | Functions 3 and 11. |
| BR-RPT-09 | **wrong, fixed** | See fix A-06. |
| BR-RPT-10 | completed | The rule is right. Added: the source has only 100 number rows. |
| BR-RPT-11 | ok | Value list 20 (2010-2014) and script 170, run by script 3 on file open. |
| BR-RPT-12 | ok | Script 95, all steps. |
| BR-AUTH-01 | decision | No object; decision D-50. |
| BR-AUTH-02 | ok | Extended privilege 4 gives the 10 minutes. The 12 hours are D-90. |
| BR-AUTH-03 | decision | No object; decision D-50. |
| BR-AUTH-04 | ok | Privilege set 1 is the only one with `manageAccounts=True`. |
| BR-SYS-01 | ok | File options of MBA and MBS, MBA script 3, MBS script 3. |
| BR-SYS-02 | **wrong, fixed** | See fix A-07. |
| BR-SYS-03 | decision | No object; decisions D-14, D-18, D-20, D-25. |
| BR-SYS-04 | decision | No object; target rule. |

Per domain:

| Domain | Rules | Checked | Wrong | Completed | Ok |
|---|---:|---:|---:|---:|---:|
| REG | 11 | 11 | 1 | 0 | 10 |
| EVT | 7 | 7 | 1 | 1 | 5 |
| SPN | 2 | 2 | 1 | 0 | 1 |
| PPL | 2 | 2 | 0 | 0 | 2 |
| AFF | 2 | 2 | 0 | 0 | 2 |
| STU | 7 | 7 | 0 | 0 | 7 |
| CRS | 8 | 8 | 0 | 0 | 8 |
| ENR | 15 | 15 | 0 | 1 | 14 |
| CRT | 5 | 5 | 0 | 0 | 5 |
| MAIL | 9 | 9 | 0 | 1 | 8 |
| RPT | 12 | 12 | 3 | 2 | 7 |
| AUTH | 4 | 2 | 0 | 0 | 2 |
| SYS | 4 | 2 | 1 | 0 | 1 |
| Total | 88 | 84 | 7 | 5 | 72 |

## Rules fixed

Each fix is in `07` under the same id, marked "Audit fix (2026-12-22)". The five completed rules have an "Audit note (2026-12-22)".

| Fix | Rule | It said | The object shows | Object |
|---|---|---|---|---|
| A-01 | BR-REG-03 | Every item has quantity guests + 1. | A new item starts at 1. Script 45 creates the plan items and does not recompute. An item added after the guests stays at 1 until the user leaves a guest badge field. App: guests + 1 at once (OD-07-22). | `objects/MBA.fmp12/tables/135-registration_items.txt` #13; `objects/MBA.fmp12/scripts/45-registrations.selectPackage-select.txt` steps 23-33; `objects/MBA.fmp12/scripts/38-registration_update_guests.txt` |
| A-02 | BR-EVT-06 | Without an event, the message is "Favor de seleccionar el evento." | The test is `not IsValid ( packages::event_uuid )`. An empty field is valid (inference from the function reference), so the user sees the "no tiene detalles" message. App: tests for an empty event. | `objects/MBA.fmp12/scripts/50-package_select_event.txt` steps 5, 11, 15 |
| A-03 | BR-SPN-02 | A button attaches a billing file. | No button exists, the relationship does not create records, and the table is empty. Adding a file is new in the target. | `objects/MBA.fmp12/layouts/35-Convencion.txt` key 128; `objects/MBA.fmp12/relationships/25-events_billing.txt`; `objects/MBA.fmp12/tables/141-billing.txt` |
| A-04 | BR-RPT-04 | Scope: the event. | The Reports menu is on the registration screens. There the event is that of the first plan item of the current registration. Without a plan item the search covers all events. App: the event is in the page address. | `objects/MBA.fmp12/scripts/66-events.print_Carta_de_Confirmacion.txt` step 3 (71, 72, 79 are the same); `objects/MBA.fmp12/custom-menu-sets/3-registrations.txt`; `objects/MBA.fmp12/relationships/20-event_items_events.txt` |
| A-05 | BR-RPT-06 | A menu starts the CSBS export. | Nothing starts it and no layout shows the fields. Begin and end date are the same value. The app leaves out two typed fields (OD-07-24). | `objects/MBS.fmp12/tables/140-enrollments_short_course.txt` #106-#116 |
| A-06 | BR-RPT-09 | Affiliate lists include only active affiliates. | True for scripts 81 and 84. The e-mail list, the directory and the labels print the found records. App: active only, in all five (OD-07-23). | `objects/MBS.fmp12/scripts/82-affiliates_print_email_list.txt`, `objects/MBS.fmp12/scripts/83-affiliates_print_directorio.txt`, `objects/MBS.fmp12/scripts/85-affiliates_print_labels.txt` |
| A-07 | BR-SYS-02 | Every row records who created and changed it. | Guests, sponsors, billing, professors and all tables of MBS_SendMail have no such fields. App: it records them. | `objects/MBA.fmp12/tables/134-registration_guests.txt`, `objects/MBA.fmp12/tables/140-sponsor.txt`, `objects/MBS.fmp12/tables/150-professors.txt`, `objects/MBS_SendMail.fmp12/tables/132-batches.txt` |

Places in `07` that repeated these points were changed too: OP-SPN-02 and AMB-07-02. Three open decisions are new: OD-07-22, OD-07-23, OD-07-24.

### Appendix

| Rows | Result |
|---|---|
| 53 tier1 rows (47 scripts, 6 functions) | 48 right. 5 fixed: MBA scripts 66, 71, 72, 79 (the event, A-04) and 50 (the message, A-02) |
| Sample of 40 other rows | 40 right. One got a note: `registration_items` #55 is used by relationship 28 |
| Outside the sample | MBA scripts 64 and 80 fixed, because they set the event in the same way as A-04 |

Sampled rows: MBA scripts 42, 48, 76, 82, 89; MBS scripts 4, 58, 73, 119, 131, 139, 142, 155; MBS_SendMail script 21; `registration` #1, #33; `registration_items` #16, #29, #43, #55; MBA `virtual_table` #8; `affiliates` #23; `students` #7; `short_courses` #23, #24; `enrollments_seminars` #68; `enrollments_course` #97; `calendar_short_course` #24; MBS `emails` #3, #8; functions MBA 1, 2 and MBS_SendMail 1; layouts MBA 40 and MBS 103; menus MBA 38, MBS 41, 49; file triggers of MBA and MBS_SendMail.

## Gaps: what the plan still does not understand

The operator decides which gaps matter. A gap with a default does not stop the work.

### Open questions in `01`

No answer from the client; the default is built.

| Gap | Question | In the app | Area |
|---|---|---|---|
| D-08 | Are two roles enough, without a read-only role? | two roles | 08 roles |
| D-09 | Who may delete what? | rows with money are cancelled; only an admin deletes a parent record; calendar rows stay | 08 roles |
| D-11 | Links by name, or by key? | by key | 04 schema |
| D-13 | What do the counts and the revenue mean? | one count per status; payments by payer | 07 logic |
| D-14 | Price rules | price of the chosen date, stored once | 07 logic |
| D-15 | Registration rules: hotel items, guests, badges | as built; see OD-07-01 and OD-07-10 | 07 logic |
| D-16 | Is the accounting report used? Are there billing files? | CSV export; upload of billing files | 05 API |
| D-17 | Which reports and charts are used? | reports that a user can reach; one dashboard | 06 UI |
| D-18 | Which letter texts can be edited? | templates | 06 UI |
| D-19 | Who maintains certifications, professors, sender profiles, logo? | one admin screen each | 06 UI |
| D-20 | E-mail behavior | send-all skips sent e-mails; template per batch | 07 logic |
| D-21 | 36 layouts that no live screen opens | dropped; MBA 98 and 99 are merged into UI-09 | 06 UI |
| D-22 | 32 scripts with no caller | dropped | 07 logic |
| D-23 | Grades export and import | XLSX with a preview | 05 API |
| D-24 | Which accounting system feeds `affiliates`? | no import | 05 API |
| D-25 | Is the CSBS file still sent? | CSV; see OD-07-24 | 05 API |
| D-26 | Repeating fields to child tables? | child tables | 04 schema |
| D-27 | What do the high-bit object flags do? | visible and active | 06 UI |
| D-28 | Value domains of the lists | CHECK on the columns | 04 schema |
| D-29 | Drop the MBS tables `emails` and `email_templates`? | dropped | 04 schema |
| D-31 | Fix defects, or build them as written? | fixed, each marked in 07 | 07 logic |
| D-32 | What did the deleted "settings" script do? | button dropped (group U1) | 06 UI |
| D-33 | Where do report criteria live? | in the page address, per request | 06 UI |
| D-34 | How many labels per run? | the user enters a quantity | 07 logic |
| D-35 | Are the menu sets `sponsors` and `courses` used? | dropped | 06 UI |
| D-36 | Drop the orphan default objects? | dropped (group U6) | 04 schema |
| D-37 | Drop the dead references? | dropped (group U4) | 07 logic |
| D-38 | Drop unused relationships and functions? | dropped | 04 schema |
| D-39 | Display quirks | show the intended data | 06 UI |
| D-40 | External access (ODBC, API)? | none | 08 roles |
| D-41 | Commands that the copied menus leave out | each screen has its own actions | 06 UI |
| D-42 | Behavior recorded as written | built as written | 07 logic |
| D-100 | Is serial numbering on, and which numbers do people use? | the app starts its own series | 04 schema |
| D-101 | Must the three enrollment forms work the same way? | one dialog | 06 UI |
| D-102 | Do students who dropped out get the e-mail? | yes, as the source | 07 logic |
| D-103 | Which affiliate e-mail address is current? | both are kept | 06 UI |
| D-104 | Count graduates or their enrollments? Seminar reports? | graduated certifications; no seminar report | 06 UI |
| D-105 | Do passed electives count toward a certification? | no, as the source | 07 logic |
| D-106 | Price per item on the affiliate invoice? Columns of the affiliate table? | price per item is shown | 06 UI |

Other items in `01` with a default only:

| Gap | Topic | Default | Area |
|---|---|---|---|
| D-46 | What to retire, simplify, keep | default list | 03 plan |
| D-49 | Number of users | fewer than 10 staff, fewer than 5 at once | 08 roles |
| D-54 | Exceptions per record or field | delete rules only | 08 roles |
| D-72 | Desktop, tablet, offline | desktop browser | 06 UI |
| D-73 | Most-used screens | taken from the start layouts | 06 UI |
| D-74 | Density and navigation | list, form and table per area | 06 UI |
| D-75 | Accessibility | WCAG 2.2 AA | 06 UI |
| D-77 | Pain points of today | none known | 06 UI |

### Open decisions in the documents

Some repeat a question of `01`; they stay listed so that each document is complete. The text and the default are in the document with the same number. OD-03-05 is decided and OD-05-05 is superseded, so they are not counted.

| Gap | Decision | Area |
|---|---|---|
| OD-02-02 | Port the karbonfm CSS, or write a new one | 02 stack |
| OD-03-01 | Seed sizes match the mockups | 03 plan |
| OD-03-02 | Design pages in plain CSS | 03 plan |
| OD-03-03 | Order of I3 and I4 | 03 plan |
| OD-03-04 | UI-24 and UI-32 built while D-17 and D-19 are open | 03 plan |
| OD-04-01 | First calendar date = the earliest date | 04 schema |
| OD-04-02 | Course enrollment status has no value list | 04 schema |
| OD-04-03 | "Nuevo" is not in the status list | 04 schema |
| OD-04-04 | Event totals count cancelled registrations | 04 schema |
| OD-04-05 | Fields with no use are dropped | 04 schema |
| OD-05-01 | One route family for the three offering kinds | 05 API |
| OD-05-02 | Send-all as a background job | 05 API |
| OD-05-03 | File format of the grades | 05 API |
| OD-05-04 | No PDF made on the server | 05 API |
| OD-06-01 | Spanish UI | 06 UI |
| OD-06-02 | One offering page for three kinds | 06 UI |
| OD-06-03 | Content of the dashboard | 06 UI |
| OD-06-04 | Door check-in as its own screen | 06 UI |
| OD-06-05 | Controls with object flags | 06 UI |
| OD-07-01 | Hotel filter on at the start | 07 logic |
| OD-07-02 | Sponsor total = promised + received | 07 logic |
| OD-07-03 | Event totals include cancelled registrations | 07 logic |
| OD-07-04 | Delete rules | 07 logic |
| OD-07-05 | Reports with no caller | 07 logic |
| OD-07-06 | Active event without items | 07 logic |
| OD-07-07 | Plan before the event; which plans are listed | 07 logic |
| OD-07-08 | Recompute quantities when a guest is removed | 07 logic |
| OD-07-09 | Charge a plan that has no items left | 07 logic |
| OD-07-10 | Two or more hotel items = Convencionista | 07 logic |
| OD-07-11 | "Ingresos" reports: price or payments | 07 logic |
| OD-07-12 | Semester: from the date, or typed | 07 logic |
| OD-07-13 | Conditions to complete a course; is 70 a pass | 07 logic |
| OD-07-14 | 2 late arrivals = 1 absence | 07 logic |
| OD-07-15 | 10 points off for each absence | 07 logic |
| OD-07-16 | Courses expire after 10 years | 07 logic |
| OD-07-17 | 30 days for a claim | 07 logic |
| OD-07-18 | What a company sees when the student paid | 07 logic |
| OD-07-19 | Price of a new manual | 07 logic |
| OD-07-20 | Check 9 class dates and 27 hours | 07 logic |
| OD-07-21 | Validate a course with another one | 07 logic |
| OD-07-22 | New item starts at guests + 1 (**new**) | 07 logic |
| OD-07-23 | Affiliate e-mail list, directory and labels: active only (**new**) | 07 logic |
| OD-07-24 | Columns and rows of the CSBS file (**new**) | 07 logic |
| OD-08-01 | Two roles (D-08) | 08 roles |
| OD-08-02 | Delete rules (D-09) | 08 roles |
| OD-08-03 | Object flags (D-27) | 08 roles |
| OD-08-04 | Sign out after 10 idle minutes | 08 roles |
| OD-08-05 | Lock after 5 failed sign-ins, 15 minutes | 08 roles |

### Unresolved targets

No row of `07`, its appendix or the `06` appendix has the disposition `unresolved`. The references that lead nowhere are in the next table.

### The 60 rows of `objects/unresolved.tsv`

| Group | Rows | What | Where | Area | Affects |
|---|---:|---|---|---|---|
| U1 | 12 | Buttons that run script id 0, the deleted "settings" script | MBA layouts 26, 28, 30, 31, 36, 37, 38, 40, 41, 44, 98, 99 | 06 UI | MBA screens; the button is dropped (D-32) |
| U2 | 13 | Calls of the 360Works Email plug-in (`<Function Missing>`) | MBS_SendMail scripts 8 (10 rows), 9, 10, 12 | 05 API | EXT-01; BR-MAIL-04, BR-MAIL-08 (D-05) |
| U3a | 9 | Empty input slots of a dialog (field id 0) | MBA scripts 37, 81, 82, 85 | 07 logic | BR-REG-06, BR-RPT-10; no effect |
| U3b | 2 | Empty input slots of a dialog | MBS script 95, 2 of its 4 rows | 07 logic | BR-RPT-07; no effect |
| U3c | 12 | Empty input slots of a dialog in scripts with no caller | MBS scripts 77, 78, 125, 144, 145, 169 | 06 UI | UI-24; the scripts are retired (D-17) |
| U4a | 2 | Go to a deleted layout | MBS script 95, 2 of its 4 rows | 06 UI | Report of graduates by affiliate: the source page is unknown |
| U4b | 2 | Go to a deleted layout | MBS script 120 | 06 UI | Print page of the enrollment by course: the source page is unknown |
| U4c | 4 | Go to a deleted layout, in drafts | MBA script 77, MBS script 148 | 07 logic | Retired (D-22, D-37) |
| U5 | 2 | Runs a script in `sci_admin`, a file that was not exported | MBS script 30 | 07 logic | Retired (D-04) |
| U6 | 1 | Table occurrence on a base table that is missing | `objects/MBS.fmp12/table-occurrences/1065089-MBS.txt` | 04 schema | Dropped (D-36) |
| U7 | 1 | Button that goes to a layout folder | MBA layout 32 | 06 UI | UI-06 plan picker; no effect |

Rows: 12 + 13 + 9 + 2 + 12 + 2 + 2 + 4 + 2 + 1 + 1 = 60. The 23 rows of U3a, U3b and U3c are empty slots and explain nothing.

### Out of scope (demo)

| Gap | Topic | Area |
|---|---|---|
| D-47 | Deadline, budget, parallel operation | 03 plan |
| D-48 | Rollback, outage, data loss | 03 plan |
| D-53 | Who approves role changes | 08 roles |
| D-64 | Source record and file volumes | 03 plan |
| D-65 | Keys, duplicates, orphans in the source data | 03 plan |
| D-66 | Retention | 04 schema |
| D-70 | Who corrects refused rows | 03 plan |
| D-71 | Parallel writes | 03 plan |
| D-80 | Hosting, network, data residency | 02 stack |
| D-81 | CI/CD, monitoring, backup | 02 stack |
| D-82 | Security review | 08 roles |
| D-84 | One account has a different role per file | 08 roles |
| OD-02-01 | Host for a shared demo | 02 stack |

### Count by plan area

| Area | Open questions | Other items in `01` | Open decisions | Groups of `unresolved.tsv` (rows) | Out of scope | Total |
|---|---:|---:|---:|---:|---:|---:|
| 02 stack | 0 | 0 | 1 | 0 (0) | 3 | 4 |
| 03 plan | 0 | 1 | 4 | 0 (0) | 6 | 11 |
| 04 schema | 7 | 0 | 5 | 1 (1) | 1 | 14 |
| 05 API | 4 | 0 | 4 | 1 (13) | 0 | 9 |
| 06 UI | 14 | 5 | 5 | 5 (29) | 0 | 29 |
| 07 logic | 11 | 0 | 24 | 4 (17) | 0 | 39 |
| 08 roles | 3 | 2 | 5 | 0 (0) | 3 | 13 |
| **Total** | 39 | 8 | 48 | 11 (60) | 13 | 119 |

Each gap is counted once, in the area that it affects most.

## Open corrections in other documents

These documents say something that an object contradicts. Each row was checked against its object. This audit did not edit them. They are not in the gap count: the fact is known, only the text is wrong. Per document: 01 1, 02 1, 03 1, 04 8, 05 2, 06 12, 08 2; total 27.

| Id | Place | It says | The object shows | Object |
|---|---|---|---|---|
| K-01 | `02_recommendations.md` line 20 | 79 rules | 88 rules | `07_business_logic.md` |
| K-02 | `03_migration_plan.md` lines 150-156 | 79 rules; the 9 new rules have no increment | 88 rules; BR-ENR-10 to 15, BR-CRS-07, 08 and BR-CRT-05 are not assigned | `07_business_logic.md` |
| K-03 | `04_database_schema.sql` line 27 | 40 relationships need a profile | 41, and one more is `yes` | `explorers/graph/csv/relationships/` |
| K-04 | `04_database_schema.sql` lines 29-31, 664, 677 | CASCADE only where FileMaker has it; sponsor and billing are in the list | both flags are off for sponsor and billing; the cascade is a choice of the target | `objects/MBA.fmp12/relationships/21-events_sponsor.txt`, `objects/MBA.fmp12/relationships/25-events_billing.txt` |
| K-05 | `04_database_schema.sql` line 613 | the event item is copied when empty | it is copied again on every change | `objects/MBA.fmp12/tables/135-registration_items.txt` #12 |
| K-06 | `04_database_schema.sql` lines 948-950, 960-961 | cites `sql.enrollmentsCount` for ACTIVO and BAJA | the function reads the calendar status, not STATUS | `objects/MBS.fmp12/custom-functions/13-sql.enrollmentsCount.txt` |
| K-07 | `04_database_schema.sql` line 966 | total of all payments, with no note | the source adds only INDIVIDUAL and COMPAÑIA (OD-07-11) | `objects/MBS.fmp12/custom-functions/7-object.calendar.txt` |
| K-08 | `04_database_schema_appendix.md` line 454 | semester read from the typed field | from the month of the first class date (OD-07-12) | `objects/MBS.fmp12/tables/139-enrollments_course.txt` #89 |
| K-09 | `04_database_schema_appendix.md` line 730 | required courses without a pass | required and elective courses | `objects/MBS.fmp12/tables/146-student_certifications.txt` #37 |
| K-10 | `04_database_schema_appendix.md` line 1215 | relationship 5 is an identity link | the template id is one fixed value | `objects/MBS_SendMail.fmp12/tables/132-batches.txt` #5 |
| K-11 | `05_api_design_appendix.md` line 50 | keep the page of layout 73 | same fields as layout 74; its only script (145) has no caller | `objects/MBS.fmp12/layouts/73-Graduados_-_Estudiantes_por_Año_y_Afiliado.txt`, `objects/MBS.fmp12/scripts/145-graduates_total_students_by_year_and_affiliate-0.1.txt` |
| K-12 | `05_api_design_appendix.md` lines 59, 71 | scripts 115 and 116 open both layouts | 115 opens layout 90; 116 opens layout 106 | `objects/MBS.fmp12/scripts/115-enroll_course_print_hoja_de_asistencia.txt`, `objects/MBS.fmp12/scripts/116-seminar_print_hoja_de_asistencia.txt` |
| K-13 | `06_ui_spec.md` line 51 | MBA 98 and 99 are live | they only open each other | `objects/MBA.fmp12/scripts/14-event.edit.txt`, `objects/MBA.fmp12/scripts/15-event.save.txt` |
| K-14 | `06_ui_spec.md` line 65 | the three enrollment forms have Guardar | only layout 82 has it (key 59) | `objects/MBS.fmp12/layouts/82-Matricula_de_Curso.txt` |
| K-15 | `06_ui_spec.md` line 174 | Costeado por is a radio | it is a pop-up menu (key 89) | `objects/MBA.fmp12/layouts/29-Registro.txt` |
| K-16 | `06_ui_spec.md` line 175 | the guest badge names are on layout 29 | they are on layouts 64, 65 and 66 | `objects/MBA.fmp12/layouts/64-Registro_Convencionista.txt`, `objects/MBA.fmp12/layouts/65-Factura_Convencionista.txt`, `objects/MBA.fmp12/layouts/66-Factura_Individual.txt` |
| K-17 | `06_ui_spec.md` lines 200-201 | the door list is per event | the source prints it per event item (the target can differ; then say so) | `objects/MBA.fmp12/scripts/68-print_registro_puerta.txt` |
| K-18 | `06_ui_spec.md` line 234 | billing files are sorted and can be deleted | no sort order and no delete button in the source (the target can differ; then say so) | `objects/MBA.fmp12/layouts/35-Convencion.txt` key 128 |
| K-19 | `06_ui_spec.md` line 367 | key 16 is the payment | key 16 is the check number | `objects/MBS.fmp12/layouts/82-Matricula_de_Curso.txt` |
| K-20 | `06_ui_spec.md` line 371 | gives field #35 as evidence for Estatus on the form | layout 82 does not show #35, only the calendar status (D-101) | `objects/MBS.fmp12/layouts/82-Matricula_de_Curso.txt` |
| K-21 | `06_ui_spec.md` UI-20 table | no license number | layout 113 has it (key 40) (D-101) | `objects/MBS.fmp12/layouts/113-Matricula_de_Curso_Corto.txt` |
| K-22 | `06_ui_spec.md` line 527 | MBA layouts 32 and 33 open as windows | they open in the same window | `objects/MBA.fmp12/scripts/41-registrations.selectEvent-open.txt`, `objects/MBA.fmp12/scripts/44-registrations.selectPackage-open.txt` |
| K-23 | `06_ui_spec_appendix.md` lines 70-71 | keep MBA 98 and 99, no note | they only open each other | as K-13 |
| K-24 | `06_ui_spec_appendix.md` lines 103, 106, 181 | keep MBS 70, 73, 171, no note | only scripts 93, 145, 161 open them, and these have no caller | `objects/MBS.fmp12/scripts/93-students_graduation_candidates.txt`, `objects/MBS.fmp12/scripts/145-graduates_total_students_by_year_and_affiliate-0.1.txt`, `objects/MBS.fmp12/scripts/161-enroll_short_course_print_hoja_asistencia.txt` |
| K-25 | `08_auth_roles.md` line 99 | MBA relationship 1 cascades | it does not; MBA 14, MBA 20 and MBS 9 are missing from the list | `objects/MBA.fmp12/relationships/1-people_registration.txt`, `objects/MBA.fmp12/relationships/14-package_items_packages.txt`, `objects/MBA.fmp12/relationships/20-event_items_events.txt` |
| K-26 | `08_auth_roles.md` line 191 | menu 40 has no New Record | it also has no Duplicate Record | `objects/MBA.fmp12/custom-menus/40-registrations.records.txt` |
| K-27 | `01_discovery_answers.md` lines 75, 142 (D-15, D-56) | ticket quantity = guests + 1 | only after the user leaves a guest badge field; a new item starts at 1 (fix A-01) | `objects/MBA.fmp12/tables/135-registration_items.txt` #13 |

The errors in `01` that the correction pass reported are already corrected there, except K-27, which this audit found.

## What the redaction took out

The published objects have placeholders. No rule depends on a hidden value. A reader may need these:

| Placeholder | Where | What a reader loses |
|---|---|---|
| `<person-1>`, `<person-2>` | Signature blocks and texts: MBA layouts 61, 62, 63; MBS layouts 84, 92, 93, 109 | Who signs the letters and certificates. The app takes the signer from the settings (D-18). |
| `<person-3>`, `<person-4>` | MBS layouts 90, 91, 115 | Names typed on the attendance sheets and the manual receipt. It is not visible if they are professors or staff. |
| `<person-5>` to `<person-8>` | MBA layouts 48, 49 | Signer and persons honored in the sponsor letters. The text is for one past year. |
| `<person-9>` to `<person-12>` | Comments in `TrimReturnsAndSpaces`, `registration`, `enrollments_course` | Authors of comments. No effect. |
| `user_1` | Accounts of the three files | The account name. The same placeholder in three files shows that the name is the same. |
| `<smtp-host>`, `<smtp-login>`, `<password>` | MBS_SendMail script 10 | The old mail server. Not needed: Resend replaces it (D-05). The port 587 is still visible. |
| `<licence-key>`, `<licence-holder>` | MBS_SendMail script 9 | The plug-in licence. Not needed (D-05). |
| `<phone>`, `<fax>`, `<postal-box>`, `<postal-city>` | MBA layouts 48, 49; MBS layout 93 | The contact block of the letters. The office must enter it in the templates before real use. |

Text such as `<<name>>` or `<<zip>>` is a FileMaker merge field, not a redaction.

## The audit of 2026-11-21

The first audit had 79 rules, checked 75 and fixed 10 (13.3%): BR-REG-01, BR-REG-06, BR-EVT-01, BR-STU-02, BR-ENR-06, BR-MAIL-05, BR-RPT-01, BR-RPT-07, BR-RPT-10 and BR-RPT-12. Those 10 fixes are still right.

Its "ok" was not reliable. It passed BR-CRS-05, which was wrong, and all 7 rules that this audit fixed. On 2026-12-22 a correction pass compared `07` with the objects again before this audit, so the two error rates do not measure the same text. The text of the first audit is in the git history.

Still true from it: the 11 groups of `unresolved.tsv`, the 13 items out of scope, and the questions D-08 to D-42 that had no answer. New since then: D-100 to D-106 and OD-07-06 to OD-07-24.

## Skill problems

- **Tier.** Step 6 speaks of "each tier1 rule", but the template of `07` has no tier on a rule. This audit took every rule that cites an object.
- **No template.** The skill has no template for `09_audit.md`. The meaning of "wrong" and of the error rate is left to the reader, so rates of two projects cannot be compared.
- **Context of a script.** The script explorer says "the current event" for scripts that read `events::uuid` (for example MBA 66 and 71). That is only true on an event layout. The script explorer should check the layout or menu that starts the script (A-04).
- **"Started by".** Three of the 7 wrong rules named a start, or a scope, that the source does not have (A-03, A-04, A-05). The template could ask for the object that starts the rule.
- **Target written as source.** A rule row has one text for the source and the target. A separate column for the source would have shown A-01, A-06 and A-07.
- **Empty slots.** 23 of the 60 rows of `unresolved.tsv` are unused dialog inputs. They could be left out.
- **Generated appendix.** The appendix of `07` came from a script and was then corrected by hand. A new run would lose the corrections.
- **Solved since the first audit.** `leak_scan.py` now looks for secrets and names in the published files.
