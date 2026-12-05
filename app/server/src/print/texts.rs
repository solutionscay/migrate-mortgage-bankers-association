//! D-18 fixed texts of the print pages: letters, certificates, policies and acknowledgments. Each text is a
//! `document_templates` row that admins edit on UI-30; merge fields are the ones `admin::templates` lists for the
//! module. The seed writes these rows. A database seeded before I5 lacks the new rows: the print page then uses the
//! text below, so a page never comes out blank.
//!
//! The texts are synthetic summaries for the demo, not the client's policy texts.

use rusqlite::{Connection, OptionalExtension};

/// (code, module, title, source layout, body).
pub type DocText = (&'static str, &'static str, &'static str, Option<&'static str>, &'static str);

/// The texts I5 adds to the six of I1 (`admin::templates::seed_document_templates`).
pub const I5_TEXTS: &[DocText] = &[
    (
        "mba.sponsor_letter_en",
        "convention",
        "Carta a auspiciadores (inglés)",
        Some("objects/MBA.fmp12/layouts/49-Carta_Auspicio_ingles.txt"),
        "<p>{{fecha_hoy}}</p><p>{{nombre}}<br>{{auspiciador}}</p><p>Dear {{nombre}}:</p><p>The {{organizacion}} will hold the {{evento}} at {{lugar}}, from {{fecha}} to {{fecha_fin}}. The program includes educational sessions, a business forum and the convention dinner.</p><p>Sponsors like you make these events possible. For this occasion we suggest a {{categoria}} sponsorship of <b>{{monto_solicitado}}</b>.</p><p>Thank you for your continued support.</p><p>Cordially,</p><p><b>{{firmante}}</b><br>{{titulo_firmante}}</p>",
    ),
    (
        "mba.seminar_certificate",
        "convention",
        "Certificado de seminario",
        Some("objects/MBA.fmp12/layouts/62-Certificado_Seminario.txt"),
        "<h2>Certificado de participación</h2><p>La {{organizacion}} certifica que</p><h2>{{nombre}}</h2><p>completó el seminario <b>{{actividad}}</b> de la {{evento}}, ofrecido el {{fecha_actividad}} en {{lugar}}.</p>",
    ),
    (
        "mbs.course_certificate",
        "school",
        "Certificado de curso aprobado",
        Some("objects/MBS.fmp12/layouts/100-Certificado_-_CE.txt"),
        "<h2>Certificado</h2><p>Por la presente se certifica que</p><h2>{{nombre}}</h2><p>aprobó el curso <b>{{curso}}</b> ({{horas}} horas, {{creditos}} créditos), ofrecido a partir del {{fecha}}.</p>",
    ),
    (
        "mbs.grade_letter",
        "school",
        "Carta indicando notas",
        Some("objects/MBS.fmp12/layouts/92-Carta_Indicando_Notas.txt"),
        "<p>{{fecha_hoy}}</p><p>{{nombre}}<br>{{compania}}</p><p>Estimado(a) estudiante:</p><p>¡Felicitaciones! Su nota final en el curso <b>{{curso}}</b> del semestre {{semestre}} es <b>{{nota}}</b>.</p><p>Esperamos verle en el próximo semestre. Le exhortamos a continuar sus cursos para obtener su certificación.</p><p>Cordialmente,</p><p><b>{{firmante}}</b><br>{{titulo_firmante}}</p>",
    ),
    (
        "mbs.grade_letter_f",
        "school",
        "Carta de curso no aprobado",
        Some("objects/MBS.fmp12/layouts/93-Carta_F.txt"),
        "<p>{{fecha_hoy}}</p><p>{{nombre}}<br>{{compania}}</p><p>Estimado(a) estudiante:</p><p>Su nota final en el curso <b>{{curso}}</b> del semestre {{semestre}} es <b>{{nota}}</b>. Con esta nota el curso no cuenta para su certificación.</p><p>Puede matricularse otra vez en el curso. La oficina de la Escuela le orienta sobre las próximas fechas.</p><p>Cordialmente,</p><p><b>{{firmante}}</b><br>{{titulo_firmante}}</p>",
    ),
    (
        "mbs.student_rules",
        "school",
        "Reglamento de estudiantes",
        Some("objects/MBS.fmp12/layouts/84-Reglamento_Estudiantes.txt"),
        "<h2>Reglamento para estudiantes</h2><p>La Escuela ofrece cursos de educación continua para la industria hipotecaria. Este reglamento resume las normas que aplican a los estudiantes.</p><p><b>Derechos y deberes.</b> Todo estudiante tiene derecho a aprender y el deber de no obstaculizar el aprendizaje de los demás.</p><ul><li>La asistencia y la puntualidad cuentan en la nota final.</li><li>Las ausencias se notifican a la oficina antes de la clase.</li><li>El estudiante entrega las asignaciones en la fecha que indica el profesor.</li><li>La nota mínima para aprobar un curso es 70.</li></ul><p><b>Situaciones especiales.</b> El estudiante pide cita a la oficina de la Escuela. Si no queda satisfecho, escribe a la Junta de Directores, que responde por escrito.</p>",
    ),
    (
        "mbs.ssn_policy",
        "school",
        "Política de privacidad del expediente",
        Some("objects/MBS.fmp12/layouts/85-Politica_para_utilizacion_del_SS.txt"),
        "<h2>Política de privacidad del expediente</h2><p>La Escuela protege la privacidad de los expedientes de sus estudiantes.</p><ul><li>La Escuela guarda el expediente en un lugar seguro y de acceso limitado.</li><li>Solo el personal autorizado ve los números de identificación del estudiante.</li><li>Ningún documento público, lista o certificado muestra un número de identificación personal.</li><li>Una violación de estas normas es causa de acción disciplinaria.</li></ul>",
    ),
    (
        "mbs.asthma_policy",
        "school",
        "Política sobre estudiantes con asma",
        Some("objects/MBS.fmp12/layouts/87-Politica_ASMA.txt"),
        "<h2>Política sobre estudiantes que padecen asma</h2><p>La Escuela reconoce y protege el derecho de los estudiantes que padecen asma.</p><p>El estudiante que necesite medicarse por su cuenta entrega a la oficina:</p><ul><li>Una certificación médica del diagnóstico.</li><li>Evidencia del adiestramiento sobre el uso correcto del medicamento.</li><li>El plan de acción de su médico para el horario de clases.</li></ul>",
    ),
    (
        "mbs.safety_policy",
        "school",
        "Política sobre prevención y seguridad",
        Some("objects/MBS.fmp12/layouts/89-Politica_Prevencion_y_Seguridad.txt"),
        "<h2>Política sobre prevención y seguridad escolar</h2><p>La Escuela protege el derecho de sus estudiantes a estudiar en un ambiente libre de acoso y abuso.</p><ul><li>Las tardanzas y ausencias siguen la política de asistencia de la Escuela.</li><li>El profesor maneja la disciplina en el salón y la informa a la oficina.</li><li>Todo incidente de acoso se informa a la oficina el mismo día.</li></ul>",
    ),
    (
        "mbs.receipt_ack",
        "school",
        "Acuse de recibo",
        Some("objects/MBS.fmp12/layouts/86-Acuse_de_Recibo.txt"),
        "<h2>Acuse de recibo</h2><p>Yo, <b>{{nombre}}</b>, estudiante de la Escuela, certifico que recibí y leí la «Política de privacidad del expediente».</p>",
    ),
    (
        "mbs.safety_asthma_ack",
        "school",
        "Acuse de recibo: seguridad y asma",
        Some("objects/MBS.fmp12/layouts/88-Acuse_de_Recibo_Seguridad_y_ASMA.txt"),
        "<h2>Acuse de recibo</h2><p>Yo, <b>{{nombre}}</b>, estudiante de la Escuela, certifico que recibí y leí la «Política sobre estudiantes que padecen asma» y la «Política sobre prevención y seguridad escolar».</p>",
    ),
    (
        "mbs.manual_rules_ack",
        "school",
        "Acuse de recibo: manual y reglamento",
        Some("objects/MBS.fmp12/layouts/91-Acuse_de_Recibo_Manual_y_Reglamento.txt"),
        "<h2>Acuse de recibo</h2><p>Yo, <b>{{nombre}}</b>, estudiante del curso {{curso}}, certifico que recibí el manual del curso y el «Reglamento para estudiantes», y que me comprometo a cumplirlos.</p>",
    ),
];

/// The body of a text: the `document_templates` row, else the default above (or the I1 seed text).
pub fn body(conn: &Connection, code: &str) -> rusqlite::Result<String> {
    let row: Option<String> =
        conn.query_row("SELECT body_html FROM document_templates WHERE code = ?1", [code], |r| r.get(0)).optional()?;
    Ok(row.unwrap_or_else(|| I5_TEXTS.iter().find(|t| t.0 == code).map(|t| t.4.to_owned()).unwrap_or_default()))
}

/// The title of a text (for the page title of policies), same fallback.
pub fn title(conn: &Connection, code: &str) -> rusqlite::Result<String> {
    let row: Option<String> =
        conn.query_row("SELECT title FROM document_templates WHERE code = ?1", [code], |r| r.get(0)).optional()?;
    Ok(row.unwrap_or_else(|| I5_TEXTS.iter().find(|t| t.0 == code).map(|t| t.2.to_owned()).unwrap_or_default()))
}
