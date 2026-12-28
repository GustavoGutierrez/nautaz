//! Spec 057 (N07–N13): strings of the «Inicio», «Proyectos» and «Informes» pages. One table
//! with both languages per key: a key without one of them does not compile.

use crate::engines_i18n::strings;
use crate::i18n::Locale;

/// [`tr_lib`] with `{n}` replaced.
pub fn tr_lib_n(locale: Locale, key: LibKey, n: impl std::fmt::Display) -> String {
    tr_lib(locale, key).replace("{n}", &n.to_string())
}

/// «1 suite», «3 suites».
pub fn count(locale: Locale, n: u64, one: LibKey, many: LibKey) -> String {
    tr_lib_n(locale, if n == 1 { one } else { many }, n)
}

strings! {
    LibKey, tr_lib;

    // Navigation and start.
    Home: "Inicio", "Home";
    Projects: "Proyectos", "Projects";
    Reports: "Informes", "Reports";
    Agents: "Agentes", "Agents";
    Engines: "Motores web", "Web engines";
    HomeTooltip: "Inicio: agentes, proyectos, informes y motores",
        "Home: agents, projects, reports and engines";
    Spaces: "Espacios", "Spaces";
    BackHome: "Volver al inicio", "Back to home";
    BackSpaces: "Volver a los espacios", "Back to spaces";
    BackList: "Volver a la lista", "Back to the list";
    HomeTitle: "¿Qué quieres hacer?", "What do you want to do?";
    HomeBody: "Los espacios que abra tu agente aparecerán aquí.",
        "The spaces your agent opens will show here.";
    HomeBodySpaces: "Tus espacios siguen abiertos. Vuelve a ellos cuando quieras.",
        "Your spaces are still open. Go back to them whenever you want.";
    AgentsNone: "Conecta tu agente para que abra y revise páginas aquí.",
        "Connect your agent so it can open and review pages here.";
    AgentsOne: "1 agente conectado.", "1 agent connected.";
    AgentsMany: "{n} agentes conectados.", "{n} agents connected.";
    AgentsManage: "Ver agentes", "See agents";
    ProjectsNone: "Guarda las pruebas de un sitio y repítelas cuando quieras.",
        "Keep the tests of a site and repeat them whenever you want.";
    ProjectsOne: "1 proyecto registrado.", "1 registered project.";
    ProjectsMany: "{n} proyectos registrados.", "{n} registered projects.";
    ProjectsRunning: "Se está ejecutando «{n}».", "“{n}” is running.";
    ProjectsOpen: "Ver proyectos", "See projects";
    ReportsNone: "Aquí verás los resultados de tus pruebas. No hace falta un motor para leerlos.",
        "The results of your tests will show here. Reading them needs no engine.";
    ReportsLast: "Último: {n}.", "Latest: {n}.";
    ReportsOpen: "Ver informes", "See reports";
    EnginesReady: "Esta ventana usa Chromium {n}.", "This window uses Chromium {n}.";
    EnginesReadyShort: "Esta ventana ya puede abrir páginas.", "This window can already open pages.";
    HandoffWaiting: "Un agente te ha pedido el control de un espacio.",
        "An agent asked you to take control of a space.";
    HandoffGo: "Ver el espacio", "See the space";
    Loading: "Leyendo…", "Reading…";
    Refresh: "Actualizar", "Refresh";
    Cancel: "Cancelar", "Cancel";

    // Projects.
    ProjectsIntro: "Un proyecto es una carpeta con pruebas y un archivo «nautaz.project.json». Nautaz solo guarda dónde está.",
        "A project is a folder with tests and a “nautaz.project.json” file. Nautaz only keeps where it is.";
    ProjectsEmptyTitle: "Todavía no hay proyectos", "No projects yet";
    ProjectsEmptyBody: "Añade una carpeta que ya tenga «nautaz.project.json» o crea un proyecto en una carpeta tuya. No hace falta un motor para prepararlo.",
        "Add a folder that already has “nautaz.project.json”, or create a project in a folder of yours. Preparing it needs no engine.";
    PickProject: "Elige un proyecto de la lista para ver sus pruebas.",
        "Choose a project of the list to see its tests.";
    Add: "Añadir proyecto", "Add project";
    Create: "Crear proyecto", "Create project";
    AddHint: "La carpeta que contiene «nautaz.project.json».",
        "The folder that has “nautaz.project.json”.";
    CreateHint: "Nautaz escribirá «nautaz.project.json» y, si no hay pruebas, una de ejemplo. No cambia ningún archivo que ya exista.",
        "Nautaz will write “nautaz.project.json” and, if there are no tests, an example. It changes no file that already exists.";
    Folder: "Carpeta", "Folder";
    BaseUrl: "Dirección del sitio", "Address of the site";
    BaseUrlHint: "Opcional. Sin ella se usa http://localhost:3000.",
        "Optional. Without it, http://localhost:3000 is used.";
    Browse: "Buscar…", "Browse…";
    ChooserTitle: "Elige la carpeta del proyecto", "Choose the project folder";
    ChooserAccept: "Elegir", "Choose";
    ChooserFailed: "No se pudo usar el selector de carpetas. Escribe la ruta.",
        "The folder chooser could not be used. Type the path.";
    NoChooser: "Este sistema no tiene selector de carpetas. Escribe la ruta.",
        "This system has no folder chooser. Type the path.";
    WhyFolder: "Indica antes una carpeta.", "Choose a folder first.";
    WhyBusy: "Hay otra operación en curso.", "Another operation is in progress.";
    ProjectReady: "Sin errores", "No mistakes";
    ProjectInvalid: "Con errores", "With mistakes";
    ProjectMissing: "No se encuentra", "Not found";
    MissingHint: "La carpeta se movió o se borró. Quita el proyecto de la lista y añádelo otra vez desde su sitio nuevo.",
        "The folder was moved or deleted. Remove the project from the list and add it again from its new place.";
    Problems: "Qué hay que corregir", "What to fix";
    ProblemsMore: "Hay más errores que no se muestran.", "There are more mistakes that are not shown.";
    InvalidHint: "Corrige los archivos con tu editor. La lista se actualiza sola.",
        "Fix the files with your editor. The list updates by itself.";
    Suites: "Suites", "Suites";
    SuitesOne: "1 suite", "1 suite";
    SuitesMany: "{n} suites", "{n} suites";
    ScenariosOne: "1 escenario", "1 scenario";
    ScenariosMany: "{n} escenarios", "{n} scenarios";
    FeaturesOne: "1 archivo", "1 file";
    FeaturesMany: "{n} archivos", "{n} files";
    Viewports: "Viewports", "Viewports";
    ViewportsNone: "El tamaño por defecto", "The default size";
    Engine: "Motor", "Engine";
    EngineAvailable: "Chromium, disponible en esta ventana", "Chromium, available in this window";
    EngineNeeded: "Chromium, no disponible en esta ventana", "Chromium, not available in this window";
    Secrets: "Secretos", "Secrets";
    SecretsSet: "Definidos en el entorno: {n}", "Set in the environment: {n}";
    SecretsMissing: "Faltan en el entorno: {n}", "Missing in the environment: {n}";
    LastUsed: "Última ejecución", "Last run";
    Never: "Nunca", "Never";
    Run: "Ejecutar pruebas", "Run tests";
    OpenFolder: "Abrir carpeta", "Open folder";
    ProjectReports: "Ver sus informes", "See its reports";
    Remove: "Quitar de la lista", "Remove from the list";
    RemoveConfirm: "¿Quitar «{n}» de la lista? Sus archivos y sus informes no se tocan.",
        "Remove “{n}” from the list? Its files and its reports are not touched.";
    RemoveNow: "Quitar «{n}»", "Remove “{n}”";
    DoneAdded: "Proyecto añadido.", "Project added.";
    DoneKnown: "Ese proyecto ya estaba en la lista.", "That project was already in the list.";
    DoneCreated: "Proyecto creado. Edita sus archivos con tu editor.",
        "Project created. Edit its files with your editor.";
    DoneRemoved: "Proyecto quitado de la lista. Sus archivos siguen en su carpeta.",
        "Project removed from the list. Its files are still in their folder.";
    WhyInvalid: "Corrige antes los errores del proyecto.", "Fix the mistakes of the project first.";
    WhyMissing: "La carpeta del proyecto no está.", "The folder of the project is not there.";
    WhyEngine: "Estas pruebas necesitan Chromium y esta ventana no lo tiene.",
        "These tests need Chromium and this window does not have it.";
    WhySecrets: "Cierra Nautaz y ábrelo con estas variables de entorno: {n}",
        "Close Nautaz and open it with these environment variables: {n}";
    WhySocket: "Esta ventana no ofrece un socket local, y las pruebas lo necesitan. Cierra el otro Nautaz o abre este sin «--no-socket».",
        "This window serves no local socket, and tests need one. Close the other Nautaz or open this one without “--no-socket”.";
    WhyRunning: "Ya hay unas pruebas en marcha.", "Some tests are already running.";

    // The run.
    RunStarting: "Preparando las pruebas…", "Preparing the tests…";
    RunProgress: "Ejecutando: {n}", "Running: {n}";
    RunCancelling: "Cancelando y cerrando los espacios de las pruebas…",
        "Cancelling and closing the spaces of the tests…";
    RunPassed: "Las pruebas han pasado.", "The tests passed.";
    RunFailed: "Hay pruebas que no han pasado.", "Some tests did not pass.";
    RunCancelled: "Pruebas canceladas. No cuentan como superadas.",
        "Tests cancelled. They do not count as passed.";
    RunUnknown: "Las pruebas han terminado sin un resultado claro. Mira el informe.",
        "The tests ended without a clear result. See the report.";
    RunInterrupted: "Las pruebas se interrumpieron antes de terminar. No cuentan como superadas.",
        "The tests were interrupted before they ended. They do not count as passed.";
    RunRefused: "Las pruebas no han empezado y no se ha escrito nada.",
        "The tests did not start and nothing was written.";
    RunHint: "Puedes ver los espacios de las pruebas mientras tanto.",
        "You can watch the spaces of the tests meanwhile.";
    RunCancel: "Cancelar pruebas", "Cancel tests";
    RunSpaces: "Ver espacios", "See spaces";
    RunReport: "Ver el informe", "See the report";
    TestsFailed: "{n} con fallos", "{n} failed";
    TestsPassed: "{n} superadas", "{n} passed";

    // Reports.
    ReportsIntro: "Se leen directamente de las carpetas de tus proyectos y de la evidencia exportada.",
        "Read straight from the folders of your projects and from exported evidence.";
    ReportsEmptyTitle: "Todavía no hay informes", "No reports yet";
    ReportsEmptyBody: "Aparecerán al ejecutar las pruebas de un proyecto o cuando tu agente exporte la evidencia de un espacio.",
        "They will show when you run the tests of a project or when your agent exports the evidence of a space.";
    ReportsFilteredTitle: "Ningún informe cumple los filtros", "No report matches the filters";
    ClearFilters: "Quitar filtros", "Clear filters";
    PickReport: "Elige un informe de la lista para ver su resumen.",
        "Choose a report of the list to see its summary.";
    FilterProject: "Proyecto", "Project";
    FilterResult: "Resultado", "Result";
    FilterDate: "Fecha", "Date";
    AllProjects: "Todos los proyectos", "All projects";
    AllResults: "Todos los resultados", "All results";
    AllDates: "Cualquier fecha", "Any date";
    LastDay: "Últimas 24 horas", "Last 24 hours";
    LastWeek: "Últimos 7 días", "Last 7 days";
    LastMonth: "Últimos 30 días", "Last 30 days";
    Passed: "Superado", "Passed";
    Failed: "Con fallos", "Failed";
    Cancelled: "Cancelado", "Cancelled";
    Unknown: "Sin resultado", "No result";
    Incomplete: "Incompleto", "Incomplete";
    Unreadable: "Ilegible", "Unreadable";
    UnknownSchema: "Formato desconocido", "Unknown format";
    TooLarge: "Demasiado grande", "Too large";
    Refused: "Rechazado", "Refused";
    IncompleteHint: "Falta su resumen: las pruebas siguen en marcha, se interrumpieron o alguien borró el archivo. No cuenta como superado.",
        "Its summary is missing: the tests are still running, were interrupted, or someone deleted the file. It does not count as passed.";
    UnreadableHint: "Su archivo está dañado o no se puede leer.",
        "Its file is damaged or cannot be read.";
    UnknownSchemaHint: "Lo escribió otra versión de Nautaz u otro programa.",
        "It was written by another version of Nautaz or by another program.";
    TooLargeHint: "Su archivo supera el tamaño que Nautaz lee.",
        "Its file is larger than Nautaz reads.";
    RefusedHint: "Es un enlace a un sitio fuera de su carpeta. Nautaz no lo sigue.",
        "It is a link to a place outside its folder. Nautaz does not follow it.";
    Evidence: "Evidencia de un espacio", "Evidence of a space";
    EvidenceShort: "Evidencia", "Evidence";
    Date: "Fecha", "Date";
    DateFolder: "{n} (la de la carpeta)", "{n} (that of the folder)";
    Duration: "Duración", "Duration";
    Tests: "Pruebas", "Tests";
    Size: "Tamaño", "Size";
    AtLeast: "Más de {n}", "Over {n}";
    NotRecorded: "No consta", "Not recorded";
    EngineUnknown: "motor no registrado", "engine not recorded";
    Files: "Archivos", "Files";
    OpenReport: "Abrir informe completo", "Open full report";
    OpenReportHint: "Se abre en el navegador de tu sistema.", "It opens in the browser of your system.";
    WhyNoPage: "Este informe no tiene una página que abrir.", "This report has no page to open.";
    Opened: "Informe abierto en el navegador de tu sistema.",
        "Report opened in the browser of your system.";
    Cells: "Suites y tamaños", "Suites and sizes";
    Failures: "Fallos", "Failures";
    Steps: "Pasos", "Steps";
    MoreCut: "Hay más de lo que se muestra aquí. Está completo en los archivos.",
        "There is more than what shows here. The files have all of it.";
    NotRun: "No ejecutada", "Not run";
    ListCut: "La lista está recortada: hay informes más antiguos que no se muestran. Usa los filtros.",
        "The list is cut: there are older reports that are not shown. Use the filters.";
    SourceMissing: "No se encuentra el proyecto «{n}»: sus informes no se pueden leer.",
        "The project “{n}” is not found: its reports cannot be read.";
    SourceInvalid: "El archivo del proyecto «{n}» tiene errores: no se sabe dónde están sus informes.",
        "The file of the project “{n}” has mistakes: where its reports are is not known.";
    SourceOutside: "Los informes de «{n}» están fuera de su carpeta. Nautaz no los lee.",
        "The reports of “{n}” are outside its folder. Nautaz does not read them.";
    SourceUnreadable: "No se puede leer la carpeta de informes de «{n}».",
        "The report folder of “{n}” cannot be read.";
    SourceEvidence: "la evidencia", "the evidence";

    // Failures.
    FailNotProject: "En esa carpeta no hay un archivo de proyecto. Elige otra o crea un proyecto en ella.",
        "That folder has no project file. Choose another one or create a project in it.";
    FailExists: "Esa carpeta ya tiene un proyecto. No se ha cambiado: añádelo en lugar de crearlo.",
        "That folder already has a project. It was not changed: add it instead of creating it.";
    FailInvalid: "El archivo del proyecto tiene errores.", "The project file has mistakes.";
    FailMissing: "El proyecto ya no está en esa carpeta.", "The project is no longer in that folder.";
    FailUnreadable: "No se puede leer el archivo del proyecto. Comprueba sus permisos.",
        "The project file cannot be read. Check its permissions.";
    FailWrite: "No se puede escribir en esa carpeta. Comprueba sus permisos.",
        "That folder cannot be written. Check its permissions.";
    FailList: "La lista de proyectos no se puede leer. El archivo se conserva aparte la próxima vez que añadas uno.",
        "The list of projects cannot be read. The file is kept aside the next time you add one.";
    FailListNewer: "La lista de proyectos es de una versión posterior de Nautaz. Actualiza Nautaz para cambiarla.",
        "The list of projects is from a newer version of Nautaz. Update Nautaz to change it.";
    FailListWrite: "No se pudo guardar la lista de proyectos.", "The list of projects could not be saved.";
    FailLimit: "Hay demasiados proyectos en la lista. Quita alguno.",
        "There are too many projects in the list. Remove one.";
    FailConnect: "No se pudo hablar con esta ventana.", "This window could not be reached.";
    FailReportGone: "Ese informe ya no está. Alguien lo movió o lo borró.",
        "That report is gone. Someone moved or deleted it.";
    FailOpen: "El sistema no pudo abrirlo.", "The system could not open it.";
    FailOther: "No se pudo completar.", "It could not be completed.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n07_both_languages_have_text_and_the_same_placeholders() {
        for key in LibKey::ALL {
            let [es, en] = [Locale::Es, Locale::En].map(|locale| tr_lib(locale, *key));
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "{key:?}");
            assert_eq!(es.contains("{n}"), en.contains("{n}"), "{key:?}");
        }
    }
}
