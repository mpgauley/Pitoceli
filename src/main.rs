use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Sheet {
    name: String,
    kind: String,
    #[serde(default)]
    columns: Vec<Value>,
    #[serde(default)]
    index: Vec<Value>,
    #[serde(default)]
    data: Vec<Vec<Value>>,
    #[serde(default)]
    library: Option<String>,
    #[serde(default, skip_serializing)]
    view_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LibraryRequirement {
    name: String,
    version: String,
}

#[derive(Serialize, Deserialize)]
struct WorkbookFile {
    format: String,
    version: u32,
    python_environment: String,
    sheets: Vec<Sheet>,
    #[serde(default)]
    python_code: Vec<String>,
    #[serde(default)]
    requirements: Vec<LibraryRequirement>,
}

#[derive(Clone, Copy)]
enum FileAction {
    New,
    Open,
    Save,
    SaveAs,
    ImportCsv,
    ImportXlsx,
    ExportXlsx,
    EditPythonScript,
}

#[derive(Clone, Copy)]
enum LibraryAction {
    Install,
    List,
}

struct PythonWorker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl PythonWorker {
    fn start() -> Result<Self, String> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let executable_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf));
        let worker_name = format!("pitoceli-worker{}", std::env::consts::EXE_SUFFIX);
        let bundled_worker = executable_dir
            .as_ref()
            .map(|path| path.join("pitoceli-worker").join(&worker_name))
            .filter(|path| path.is_file());

        let mut command = if let Some(worker) = bundled_worker {
            let mut command = Command::new(worker);
            command.current_dir(executable_dir.as_deref().unwrap_or(&root));
            command
        } else {
            let venv_python = if cfg!(windows) {
                root.join(".venv").join("Scripts").join("python.exe")
            } else {
                root.join(".venv").join("bin").join("python")
            };
            let python = if venv_python.exists() {
                venv_python
            } else if cfg!(windows) {
                PathBuf::from("python")
            } else {
                PathBuf::from("python3")
            };
            let worker_path = root.join("python").join("worker.py");
            let mut command = Command::new(python);
            command.arg("-u").arg(worker_path).current_dir(&root);
            command
        };

        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not start the Python worker: {error}"))?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| "Could not open Python worker input".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Could not open Python worker output".to_string())?;
        Ok(Self {
            child,
            input,
            output: BufReader::new(stdout),
        })
    }

    fn request(&mut self, request: Value) -> Result<Value, String> {
        serde_json::to_writer(&mut self.input, &request)
            .map_err(|error| format!("Could not encode Python request: {error}"))?;
        self.input
            .write_all(b"\n")
            .and_then(|_| self.input.flush())
            .map_err(|error| format!("Could not send request to Python: {error}"))?;

        let mut response = String::new();
        let bytes = self
            .output
            .read_line(&mut response)
            .map_err(|error| format!("Could not read Python response: {error}"))?;
        if bytes == 0 {
            return Err("Python worker exited unexpectedly; check the Python dependencies.".into());
        }
        serde_json::from_str(&response)
            .map_err(|error| format!("Invalid response from Python: {error}"))
    }
}

impl Drop for PythonWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct PitoceliApp {
    worker: Option<PythonWorker>,
    sheets: Vec<Sheet>,
    active_sheet: usize,
    edits: HashMap<(String, usize, usize), String>,
    column_widths: HashMap<(String, usize), f32>,
    command: String,
    python_script: String,
    python_script_edit: String,
    python_script_viewer_open: bool,
    output: String,
    status: String,
    workbook_path: Option<PathBuf>,
    python_code: Vec<String>,
    requirements: Vec<LibraryRequirement>,
    history_expanded: bool,
    install_extension_open: bool,
    extension_name: String,
    extension_options: Vec<String>,
    installed_libraries: Vec<LibraryRequirement>,
    installed_libraries_open: bool,
    pending_install: Option<Receiver<(PythonWorker, Result<Value, String>)>>,
    installing_library: Option<String>,
}

impl PitoceliApp {
    fn new() -> Self {
        let mut app = Self {
            worker: None,
            sheets: Vec::new(),
            active_sheet: 0,
            edits: HashMap::new(),
            column_widths: HashMap::new(),
            command: String::new(),
            python_script: build_python_script(&[]),
            python_script_edit: String::new(),
            python_script_viewer_open: false,
            output: "Python is ready. Try: df = pd.DataFrame({'A': [1, 2], 'B': [3, 4]})".into(),
            status: "Starting Python…".into(),
            workbook_path: None,
            python_code: Vec::new(),
            requirements: Vec::new(),
            history_expanded: false,
            install_extension_open: false,
            extension_name: String::new(),
            extension_options: Vec::new(),
            installed_libraries: Vec::new(),
            installed_libraries_open: false,
            pending_install: None,
            installing_library: None,
        };
        match PythonWorker::start() {
            Ok(worker) => {
                app.worker = Some(worker);
                app.request(json!({"action": "snapshot"}));
                if app.status.is_empty() || app.status == "Starting Python…" {
                    app.status = "Ready".into();
                }
            }
            Err(error) => {
                app.status = "Python unavailable".into();
                app.output = error;
            }
        }
        app
    }

    fn request(&mut self, request: Value) -> bool {
        let result = match self.worker.as_mut() {
            Some(worker) => worker.request(request),
            None => {
                self.status = if self.pending_install.is_some() {
                    "Python library installation in progress".into()
                } else {
                    "Python unavailable".into()
                };
                return false;
            }
        };
        match result {
            Ok(response) => self.apply_response(response),
            Err(error) => {
                self.status = "Python error".into();
                self.output = error;
                false
            }
        }
    }

    fn apply_response(&mut self, response: Value) -> bool {
        if let Some(extensions) = response.get("extensions") {
            match serde_json::from_value::<Vec<String>>(extensions.clone()) {
                Ok(extensions) => self.extension_options = extensions,
                Err(error) => {
                    self.status = format!("Invalid Python library list: {error}");
                    return false;
                }
            }
        }
        if let Some(libraries) = response.get("installed_extensions") {
            match serde_json::from_value::<Vec<LibraryRequirement>>(libraries.clone()) {
                Ok(libraries) => self.installed_libraries = libraries,
                Err(error) => {
                    self.status = format!("Invalid installed library list: {error}");
                    return false;
                }
            }
        }
        if let Some(sheets) = response.get("sheets") {
            match serde_json::from_value::<Vec<Sheet>>(sheets.clone()) {
                Ok(sheets) => {
                    self.sheets = sheets;
                    if self.active_sheet >= self.sheets.len() {
                        self.active_sheet = self.sheets.len().saturating_sub(1);
                    }
                    self.edits.clear();
                }
                Err(error) => {
                    self.status = format!("Invalid worksheet data: {error}");
                    return false;
                }
            }
            if let Some(code) = response.get("python_code") {
                match serde_json::from_value::<Vec<String>>(code.clone()) {
                    Ok(code) => self.python_code = code,
                    Err(error) => {
                        self.status = format!("Invalid Python history: {error}");
                        return false;
                    }
                }
            }
            if let Some(requirements) = response.get("requirements") {
                match serde_json::from_value::<Vec<LibraryRequirement>>(requirements.clone()) {
                    Ok(requirements) => self.requirements = requirements,
                    Err(error) => {
                        self.status = format!("Invalid chart requirements: {error}");
                        return false;
                    }
                }
            }
        }
        if response.get("ok").and_then(Value::as_bool) == Some(false) {
            self.output = response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Python command failed")
                .to_string();
            self.status = "Python error".into();
            return false;
        }
        if let Some(result) = response.get("result").and_then(Value::as_str) {
            if !result.is_empty() {
                self.output = result.to_string();
            }
        }
        self.status = "Ready".into();
        true
    }

    fn poll_installation(&mut self) {
        let result = match self.pending_install.as_ref() {
            Some(receiver) => match receiver.try_recv() {
                Ok(result) => Some(Ok(result)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        match result {
            Some(Ok((worker, response))) => {
                self.worker = Some(worker);
                self.pending_install = None;
                self.installing_library = None;
                match response {
                    Ok(response) => {
                        if self.apply_response(response) {
                            self.extension_name.clear();
                            self.install_extension_open = false;
                        }
                    }
                    Err(error) => {
                        self.status = "Python error".into();
                        self.output = error;
                    }
                }
            }
            Some(Err(())) => {
                self.pending_install = None;
                self.installing_library = None;
                self.status = "Python error".into();
                self.output = "Python library installation ended unexpectedly.".into();
            }
            None => {}
        }
    }

    fn save_python_script(&mut self, save_as: bool) {
        let path = if save_as {
            None
        } else {
            self.workbook_path.clone()
        }
        .or_else(|| {
            rfd::FileDialog::new()
                .add_filter("Python script", &["py"])
                .set_file_name("workbook.py")
                .save_file()
        });
        let Some(path) = path else { return };
        let path = with_extension(path, "py");
        let script = self.python_script.clone();
        match std::fs::write(&path, script).map_err(|error| error.to_string()) {
            Ok(()) => {
                self.workbook_path = Some(path.clone());
                self.status = format!("Saved {}", path.display());
            }
            Err(error) => {
                self.status = "Save failed".into();
                self.output = error;
            }
        }
    }

    fn load_workbook(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Pitoceli workbook or Python script", &["pcel", "py"])
            .pick_file()
        else {
            return;
        };
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.eq_ignore_ascii_case("py"))
            .unwrap_or(false)
        {
            self.load_python_script(path);
            return;
        }
        let loaded = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|contents| {
                serde_json::from_str::<WorkbookFile>(&contents).map_err(|error| error.to_string())
            });
        match loaded {
            Ok(document) => {
                if !document.python_code.is_empty() || !document.requirements.is_empty() {
                    let libraries = document
                        .requirements
                        .iter()
                        .map(|requirement| format!("{} {}", requirement.name, requirement.version))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let description = format!(
                        "This workbook will install chart libraries{} and execute saved Python commands. Only continue if you trust this file.",
                        if libraries.is_empty() {
                            String::new()
                        } else {
                            format!(" ({libraries})")
                        }
                    );
                    if rfd::MessageDialog::new()
                        .set_title("Trust workbook Python code?")
                        .set_description(description)
                        .set_buttons(rfd::MessageButtons::YesNo)
                        .show()
                        != rfd::MessageDialogResult::Yes
                    {
                        self.status = "Workbook open cancelled".into();
                        return;
                    }
                }
                match serde_json::to_value(document) {
                    Ok(payload) => {
                        if self.request(json!({"action": "load", "document": payload})) {
                            self.workbook_path = Some(path);
                            self.python_script = build_python_script(&self.python_code);
                            self.output =
                                "Workbook loaded into the active Python environment.".into();
                        }
                    }
                    Err(error) => {
                        self.status = "Open failed".into();
                        self.output = error.to_string();
                    }
                }
            }
            Err(error) => {
                self.status = "Open failed".into();
                self.output = error;
            }
        }
    }

    fn load_python_script(&mut self, path: PathBuf) {
        let script = match std::fs::read_to_string(&path) {
            Ok(script) => script,
            Err(error) => {
                self.status = "Open failed".into();
                self.output = error.to_string();
                return;
            }
        };
        if rfd::MessageDialog::new()
            .set_title("Run Python script?")
            .set_description(
                "This script will execute Python code in Pitoceli. Only continue if you trust it.",
            )
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            != rfd::MessageDialogResult::Yes
        {
            self.status = "Script open cancelled".into();
            return;
        }
        if self.request(json!({"action": "run_script", "code": script})) {
            self.python_script = script;
            self.workbook_path = Some(path);
            self.output = "Python script loaded.".into();
        }
    }

    fn new_workbook(&mut self) {
        if self.request(json!({"action": "new"})) {
            self.workbook_path = None;
            self.active_sheet = 0;
            self.command.clear();
            self.column_widths.clear();
            self.python_script = build_python_script(&[]);
            self.output = "New workbook created.".into();
        }
    }

    fn import_data(&mut self, excel: bool) {
        let dialog = rfd::FileDialog::new();
        let dialog = if excel {
            dialog.add_filter("Excel workbook", &["xlsx"])
        } else {
            dialog.add_filter("CSV file", &["csv"])
        };
        let Some(path) = dialog.pick_file() else {
            return;
        };
        if excel && !self.request(json!({"action": "ensure_extension", "name": "openpyxl"})) {
            return;
        }
        let name = dataframe_name(&path);
        let path = match serde_json::to_string(&path.to_string_lossy()) {
            Ok(path) => path,
            Err(error) => {
                self.status = "Import failed".into();
                self.output = error.to_string();
                return;
            }
        };
        let reader = if excel { "read_excel" } else { "read_csv" };
        self.command = format!("{name} = pd.{reader}({path})");
        self.run_command();
    }

    fn export_xlsx(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Excel workbook", &["xlsx"])
            .set_file_name("workbook.xlsx")
            .save_file()
        else {
            return;
        };
        if !self.request(json!({"action": "ensure_extension", "name": "openpyxl"})) {
            return;
        }
        self.request(json!({
            "action": "export_xlsx",
            "path": path.to_string_lossy()
        }));
    }

    fn open_library_installer(&mut self) {
        if self.request(json!({"action": "extension_options"})) {
            self.install_extension_open = true;
        }
    }

    fn open_installed_libraries(&mut self) {
        if self.request(json!({"action": "installed_extensions"})) {
            self.installed_libraries_open = true;
        }
    }

    fn install_extension(&mut self, name: String) {
        let Some(mut worker) = self.worker.take() else {
            self.status = "Python unavailable".into();
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let install_name = name.clone();
        self.pending_install = Some(receiver);
        self.installing_library = Some(name.clone());
        self.status = format!("Installing {name} with pip…");
        std::thread::spawn(move || {
            let response = worker.request(json!({
                "action": "install_extension",
                "name": install_name
            }));
            let _ = sender.send((worker, response));
        });
    }

    fn show_installed_libraries(&mut self, context: &egui::Context) {
        if !self.installed_libraries_open {
            return;
        }
        egui::Window::new("Installed Python libraries")
            .open(&mut self.installed_libraries_open)
            .show(context, |ui| {
                if self.installed_libraries.is_empty() {
                    ui.label("No installed Python libraries found.");
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            egui::Grid::new("installed_libraries")
                                .striped(true)
                                .show(ui, |ui| {
                                    ui.strong("Library");
                                    ui.strong("Version");
                                    ui.end_row();
                                    for library in &self.installed_libraries {
                                        ui.label(&library.name);
                                        ui.label(&library.version);
                                        ui.end_row();
                                    }
                                });
                        });
                }
            });
    }

    fn run_command(&mut self) {
        if self.command.trim().is_empty() {
            return;
        }
        let code = std::mem::take(&mut self.command);
        if self.request(json!({"action": "eval", "code": code})) {
            self.python_script = build_python_script(&self.python_code);
        }
    }

    fn open_python_script_viewer(&mut self) {
        self.python_script_edit = self.python_script.clone();
        self.python_script_viewer_open = true;
    }
}

impl eframe::App for PitoceliApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        context.set_visuals(egui::Visuals::light());
        self.poll_installation();
        let installation_pending = self.pending_install.is_some();
        if installation_pending {
            context.request_repaint_after(Duration::from_millis(100));
        }

        let mut file_action = None;
        let mut library_action = None;
        egui::TopBottomPanel::top("titlebar").show(context, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Pitoceli");
                ui.separator();
                ui.label(
                    self.workbook_path
                        .as_deref()
                        .and_then(Path::file_name)
                        .and_then(|name| name.to_str())
                        .unwrap_or("Untitled workbook"),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("Python environment: {}", environment_label()));
                });
            });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!installation_pending, |ui| {
                    ui.menu_button("File", |ui| {
                        if ui.button("New").clicked() {
                            file_action = Some(FileAction::New);
                            ui.close_menu();
                        }
                        if ui.button("Open…").clicked() {
                            file_action = Some(FileAction::Open);
                            ui.close_menu();
                        }
                        if ui.button("Save Python script").clicked() {
                            file_action = Some(FileAction::Save);
                            ui.close_menu();
                        }
                        if ui.button("Save script as…").clicked() {
                            file_action = Some(FileAction::SaveAs);
                            ui.close_menu();
                        }
                        if ui.button("Export data to XLSX…").clicked() {
                            file_action = Some(FileAction::ExportXlsx);
                            ui.close_menu();
                        }
                        if ui.button("Show/Edit Python script…").clicked() {
                            file_action = Some(FileAction::EditPythonScript);
                            ui.close_menu();
                        }
                        ui.menu_button("Import", |ui| {
                            if ui.button("CSV data…").clicked() {
                                file_action = Some(FileAction::ImportCsv);
                                ui.close_menu();
                            }
                            if ui.button("XLSX data…").clicked() {
                                file_action = Some(FileAction::ImportXlsx);
                                ui.close_menu();
                            }
                        });
                    });
                    ui.menu_button("Python Libraries", |ui| {
                        if ui.button("Install Library").clicked() {
                            library_action = Some(LibraryAction::Install);
                            ui.close_menu();
                        }
                        if ui.button("List Installed Libraries").clicked() {
                            library_action = Some(LibraryAction::List);
                            ui.close_menu();
                        }
                    });
                });
                ui.separator();
                ui.label("DataFrames, 2D arrays, and Python charts are worksheets");
            });
        });

        match file_action {
            Some(FileAction::New) => self.new_workbook(),
            Some(FileAction::Open) => self.load_workbook(),
            Some(FileAction::Save) => self.save_python_script(false),
            Some(FileAction::SaveAs) => self.save_python_script(true),
            Some(FileAction::ImportCsv) => self.import_data(false),
            Some(FileAction::ImportXlsx) => self.import_data(true),
            Some(FileAction::ExportXlsx) => self.export_xlsx(),
            Some(FileAction::EditPythonScript) => self.open_python_script_viewer(),
            None => {}
        }

        match library_action {
            Some(LibraryAction::Install) => self.open_library_installer(),
            Some(LibraryAction::List) => self.open_installed_libraries(),
            None => {}
        }

        if self.install_extension_open {
            let available_extensions = self.extension_options.clone();
            let mut extension_name = std::mem::take(&mut self.extension_name);
            let mut selected_extension = None;
            let installing_library = self.installing_library.clone();
            egui::Window::new("Install Library")
                .open(&mut self.install_extension_open)
                .collapsible(false)
                .show(context, |ui| {
                    if let Some(name) = &installing_library {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Installing {name} with pip…"));
                        });
                        ui.label("This may take a few minutes while pip downloads and installs dependencies.");
                    } else {
                        ui.label("Choose a common package that is not installed:");
                        if available_extensions.is_empty() {
                            ui.weak("All suggested packages are already installed.");
                        }
                        egui::ScrollArea::vertical()
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for extension in &available_extensions {
                                    if ui.button(extension).clicked() {
                                        selected_extension = Some(extension.clone());
                                    }
                                }
                            });
                        ui.separator();
                        ui.label("Or enter a package name to install with pip:");
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut extension_name);
                            if ui.button("Install").clicked()
                                && !extension_name.trim().is_empty()
                            {
                                selected_extension = Some(extension_name.trim().to_string());
                            }
                        });
                    }
                    if self.status == "Python error" && !self.output.is_empty() {
                        ui.separator();
                        ui.label(egui::RichText::new(&self.output).color(egui::Color32::RED));
                    }
                });
            self.extension_name = extension_name;
            if let Some(extension) = selected_extension {
                self.install_extension(extension);
            }
            if self.pending_install.is_some() {
                self.install_extension_open = true;
            }
        }

        if self.python_script_viewer_open {
            let mut execute_script = false;
            let mut close_viewer = false;
            egui::Window::new("Python Script")
                .open(&mut self.python_script_viewer_open)
                .resizable(true)
                .default_size([760.0, 520.0])
                .show(context, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.python_script_edit)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(24),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Execute script").clicked() {
                            execute_script = true;
                        }
                        if ui.button("Close").clicked() {
                            close_viewer = true;
                        }
                    });
                });
            if close_viewer {
                self.python_script_viewer_open = false;
            }
            if execute_script {
                let script = self.python_script_edit.clone();
                if self.request(json!({"action": "run_script", "code": script})) {
                    self.python_script = script;
                    self.command.clear();
                    self.output = "Python script executed.".into();
                }
            }
        }

        egui::TopBottomPanel::top("python_bar").show(context, |ui| {
            ui.add_enabled_ui(!installation_pending, |ui| {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Python ›");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.command)
                            .hint_text("Enter Python code…")
                            .desired_width(f32::INFINITY),
                    );
                    let run = ui.button("Run");
                    if (response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                        || run.clicked()
                    {
                        self.run_command();
                    }
                    if ui
                        .button(if self.history_expanded {
                            "Hide history"
                        } else {
                            "Show history"
                        })
                        .clicked()
                    {
                        self.history_expanded = !self.history_expanded;
                    }
                });
                if self.history_expanded {
                    ui.label(format!("Python history ({})", self.python_code.len()));
                    egui::ScrollArea::vertical()
                        .max_height(140.0)
                        .show(ui, |ui| {
                            if self.python_code.is_empty() {
                                ui.weak("No commands yet.");
                            } else {
                                for code in self.python_code.iter().rev() {
                                    if ui
                                        .selectable_label(
                                            false,
                                            egui::RichText::new(code).monospace(),
                                        )
                                        .clicked()
                                    {
                                        self.command = code.clone();
                                    }
                                }
                            }
                        });
                }
            });
        });

        let mut pending_edit: Option<(String, usize, usize, String)> = None;
        let mut pending_column_resize: Option<(String, usize, f32)> = None;
        egui::TopBottomPanel::bottom("status_bar").show(context, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.strong(&self.status);
                    ui.separator();
                    let output = ui.add_sized(
                        [ui.available_width(), ui.spacing().interact_size.y],
                        egui::Label::new(egui::RichText::new(&self.output).monospace())
                            .selectable(true),
                    );
                    output.on_hover_text(&self.output);
                });
            });
        });

        egui::TopBottomPanel::bottom("sheet_tabs").show(context, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (index, sheet) in self.sheets.iter().enumerate() {
                        if ui
                            .selectable_label(self.active_sheet == index, &sheet.name)
                            .clicked()
                        {
                            self.active_sheet = index;
                        }
                    }
                    if self.sheets.is_empty() {
                        ui.label(
                            "No worksheets. Create a DataFrame or 2D array in the Python bar.",
                        );
                    }
                });
            });
        });

        egui::CentralPanel::default().show(context, |ui| {
            ui.add_enabled_ui(!installation_pending, |ui| {
                if let Some(sheet) = self.sheets.get(self.active_sheet) {
                    if sheet.kind == "chart" {
                        ui.vertical_centered(|ui| {
                            ui.add_space(36.0);
                            ui.heading(&sheet.name);
                            ui.label(format!(
                                "{} chart · view opens in your browser",
                                sheet.library.as_deref().unwrap_or("Python")
                            ));
                            if let Some(url) = &sheet.view_url {
                                if ui.button("Open chart in browser").clicked() {
                                    context.open_url(egui::OpenUrl::new_tab(url.clone()));
                                }
                            } else {
                                ui.label(
                                    "The chart view is unavailable. Re-run its Python command.",
                                );
                            }
                        });
                    } else {
                        let sheet_name = sheet.name.clone();
                        let is_dataframe = sheet.kind == "dataframe";
                        let columns = sheet.columns.clone();
                        let data = sheet.data.clone();
                        let column_count = data
                            .iter()
                            .map(Vec::len)
                            .max()
                            .unwrap_or(0)
                            .max(columns.len());
                        let column_widths = (0..column_count)
                            .map(|column| {
                                *self
                                    .column_widths
                                    .entry((sheet_name.clone(), column))
                                    .or_insert(112.0)
                            })
                            .collect::<Vec<_>>();
                        let worksheet_width = 48.0
                            + column_widths.iter().sum::<f32>()
                            + column_count as f32 * ui.spacing().item_spacing.x;
                        egui::ScrollArea::horizontal()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_min_width(worksheet_width);
                                ui.vertical(|ui| {
                                    egui::Grid::new(("worksheet_header", &sheet_name))
                                        .min_col_width(48.0)
                                        .show(ui, |ui| {
                                            ui.add_sized(
                                                [48.0, 24.0],
                                                egui::Label::new(egui::RichText::new("#").strong()),
                                            );
                                            for column in 0..column_count {
                                                let label = if is_dataframe {
                                                    columns
                                                        .get(column)
                                                        .map(value_text)
                                                        .unwrap_or_default()
                                                } else {
                                                    column_label(column)
                                                };
                                                if let Some(width) = resizable_header_cell(
                                                    ui,
                                                    &label,
                                                    column_widths[column],
                                                    ui.make_persistent_id((
                                                        "column_resize",
                                                        &sheet_name,
                                                        column,
                                                    )),
                                                ) {
                                                    pending_column_resize =
                                                        Some((sheet_name.clone(), column, width));
                                                }
                                            }
                                            ui.end_row();
                                        });

                                    egui::ScrollArea::vertical()
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            ui.set_min_width(worksheet_width);
                                            egui::Grid::new(("worksheet_body", &sheet_name))
                                                .striped(true)
                                                .min_col_width(48.0)
                                                .show(ui, |ui| {
                                                    for (row_index, row) in data.iter().enumerate()
                                                    {
                                                        ui.add_sized(
                                                            [48.0, 24.0],
                                                            egui::Label::new(
                                                                egui::RichText::new(
                                                                    (row_index + 1).to_string(),
                                                                )
                                                                .weak(),
                                                            ),
                                                        );
                                                        for (column_index, value) in
                                                            row.iter().enumerate()
                                                        {
                                                            let key = (
                                                                sheet_name.clone(),
                                                                row_index,
                                                                column_index,
                                                            );
                                                            let cell = self
                                                                .edits
                                                                .entry(key.clone())
                                                                .or_insert_with(|| {
                                                                    value_text(value)
                                                                });
                                                            let response = ui.add_sized(
                                                                [column_widths[column_index], 24.0],
                                                                egui::TextEdit::singleline(cell)
                                                                    .margin(egui::vec2(4.0, 2.0)),
                                                            );
                                                            if response.clicked() {
                                                                self.command =
                                                                    python_literal(value);
                                                            }
                                                            let value_changed =
                                                                cell != &value_text(value);
                                                            let enter_pressed = response
                                                                .has_focus()
                                                                && ui.input(|input| {
                                                                    input.key_pressed(
                                                                        egui::Key::Enter,
                                                                    )
                                                                });
                                                            if value_changed
                                                                && (response.lost_focus()
                                                                    || enter_pressed)
                                                            {
                                                                pending_edit = Some((
                                                                    sheet_name.clone(),
                                                                    row_index,
                                                                    column_index,
                                                                    cell.clone(),
                                                                ));
                                                            }
                                                        }
                                                        ui.end_row();
                                                    }
                                                });
                                        });
                                });
                            });
                    }
                }
            });
        });

        self.show_installed_libraries(context);

        if let Some((name, row, column, value)) = pending_edit {
            self.request(json!({
                "action": "set_cell",
                "name": name,
                "row": row,
                "column": column,
                "value": value
            }));
        }
        if let Some((sheet_name, column, width)) = pending_column_resize {
            self.column_widths.insert((sheet_name, column), width);
        }
    }
}

fn resizable_header_cell(ui: &mut egui::Ui, text: &str, width: f32, id: egui::Id) -> Option<f32> {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::hover());
    let handle_width = 8.0;
    let handle_rect = egui::Rect::from_min_max(
        egui::pos2(rect.right() - handle_width, rect.top()),
        rect.right_bottom(),
    );
    let response = ui.interact(handle_rect, id, egui::Sense::drag());
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }

    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 4.0, rect.top()),
        egui::pos2(rect.right() - handle_width, rect.bottom()),
    );
    ui.painter().with_clip_rect(text_rect).text(
        egui::pos2(rect.left() + 4.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(14.0),
        ui.visuals().strong_text_color(),
    );
    ui.painter().line_segment(
        [
            egui::pos2(rect.right(), rect.top() + 4.0),
            egui::pos2(rect.right(), rect.bottom() - 4.0),
        ],
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    response
        .dragged()
        .then(|| (width + ui.input(|input| input.pointer.delta().x)).clamp(48.0, 600.0))
}

fn with_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    path.set_extension(extension);
    path
}

fn build_python_script(commands: &[String]) -> String {
    let mut script =
        String::from("import pandas as pd\nimport numpy as np\nFrame1 = pd.DataFrame([[\"\"]])\n");
    if !commands.is_empty() {
        script.push('\n');
        script.push_str(&commands.join("\n\n"));
        script.push('\n');
    }
    script
}

fn dataframe_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_else(|| "data".into());
    let mut name = stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if name.is_empty() {
        name.push_str("data");
    }
    if name
        .chars()
        .next()
        .map(|character| character.is_ascii_digit())
        .unwrap_or(false)
    {
        name.insert(0, '_');
    }
    const PYTHON_KEYWORDS: &[&str] = &[
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
        "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
        "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
        "try", "while", "with", "yield",
    ];
    if PYTHON_KEYWORDS.contains(&name.as_str()) || name == "pd" || name == "np" {
        name.push_str("_data");
    }
    name
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        _ => value.to_string(),
    }
}

fn python_literal(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(value) => {
            if *value {
                "True".into()
            } else {
                "False".into()
            }
        }
        Value::Number(value) => value.to_string(),
        Value::String(_) => value.to_string(),
        Value::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(python_literal)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(values) => format!(
            "{{{}}}",
            values
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        python_literal(&Value::String(key.clone())),
                        python_literal(value)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn column_label(mut column: usize) -> String {
    let mut label = String::new();
    loop {
        label.insert(0, (b'A' + (column % 26) as u8) as char);
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    label
}

fn environment_label() -> String {
    let worker_name = format!("pitoceli-worker{}", std::env::consts::EXE_SUFFIX);
    if std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .map(|path| path.join("pitoceli-worker").join(&worker_name).is_file())
        .unwrap_or(false)
    {
        return "Bundled Python".into();
    }

    if PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".venv")
        .exists()
    {
        ".venv".into()
    } else {
        "system Python".into()
    }
}

#[cfg(test)]
mod tests {
    use super::{build_python_script, python_literal};
    use serde_json::json;

    #[test]
    fn saved_python_script_includes_imports_and_command_history() {
        let script = build_python_script(&[
            "frame = pd.DataFrame({'value': [1]})".into(),
            "frame.head()".into(),
        ]);

        assert_eq!(
            script,
            "import pandas as pd\nimport numpy as np\nFrame1 = pd.DataFrame([[\"\"]])\n\n\
             frame = pd.DataFrame({'value': [1]})\n\n\
             frame.head()\n"
        );
    }

    #[test]
    fn selected_cell_values_are_python_literals() {
        assert_eq!(python_literal(&json!("Ada")), "\"Ada\"");
        assert_eq!(python_literal(&json!(true)), "True");
        assert_eq!(python_literal(&json!(null)), "None");
        assert_eq!(python_literal(&json!([1, "x"])), "[1, \"x\"]");
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Pitoceli",
        options,
        Box::new(|_creation_context| Ok(Box::new(PitoceliApp::new()))),
    )
}
