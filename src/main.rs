use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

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
}

#[derive(Serialize, Deserialize)]
struct WorkbookFile {
    format: String,
    version: u32,
    python_environment: String,
    sheets: Vec<Sheet>,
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
        let bundled_worker = executable_dir
            .as_ref()
            .map(|path| path.join("pitoceli-worker").join("pitoceli-worker.exe"))
            .filter(|path| path.is_file());

        let mut command = if let Some(worker) = bundled_worker {
            let mut command = Command::new(worker);
            command.current_dir(executable_dir.as_deref().unwrap_or(&root));
            command
        } else {
            let venv_python = root.join(".venv").join("Scripts").join("python.exe");
            let python = if venv_python.exists() {
                venv_python
            } else {
                PathBuf::from("python")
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
    command: String,
    output: String,
    status: String,
    workbook_path: Option<PathBuf>,
}

impl PitoceliApp {
    fn new() -> Self {
        let mut app = Self {
            worker: None,
            sheets: Vec::new(),
            active_sheet: 0,
            edits: HashMap::new(),
            command: String::new(),
            output: "Python is ready. Try: df = pd.DataFrame({'A': [1, 2], 'B': [3, 4]})".into(),
            status: "Starting Python…".into(),
            workbook_path: None,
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
                self.status = "Python unavailable".into();
                return false;
            }
        };
        match result {
            Ok(response) => {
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
            Err(error) => {
                self.status = "Python error".into();
                self.output = error;
                false
            }
        }
    }

    fn save_workbook(&mut self, save_as: bool) {
        let path = if save_as {
            None
        } else {
            self.workbook_path.clone()
        }
        .or_else(|| {
            rfd::FileDialog::new()
                .add_filter("Pitoceli workbook", &["pcel"])
                .set_file_name("workbook.pcel")
                .save_file()
        });
        let Some(path) = path else { return };
        let path = with_extension(path, "pcel");
        let document = WorkbookFile {
            format: "pcel".into(),
            version: 1,
            python_environment: ".venv".into(),
            sheets: self.sheets.clone(),
        };
        match serde_json::to_string_pretty(&document)
            .map_err(|error| error.to_string())
            .and_then(|contents| std::fs::write(&path, contents).map_err(|error| error.to_string()))
        {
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
            .add_filter("Pitoceli workbook", &["pcel"])
            .pick_file()
        else {
            return;
        };
        let loaded = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|contents| {
                serde_json::from_str::<WorkbookFile>(&contents).map_err(|error| error.to_string())
            });
        match loaded {
            Ok(document) => match serde_json::to_value(document) {
                Ok(payload) => {
                    if self.request(json!({"action": "load", "document": payload})) {
                        self.workbook_path = Some(path);
                        self.output = "Workbook loaded into the active Python environment.".into();
                    }
                }
                Err(error) => {
                    self.status = "Open failed".into();
                    self.output = error.to_string();
                }
            },
            Err(error) => {
                self.status = "Open failed".into();
                self.output = error;
            }
        }
    }

    fn run_command(&mut self) {
        if self.command.trim().is_empty() {
            return;
        }
        let code = std::mem::take(&mut self.command);
        self.request(json!({"action": "eval", "code": code}));
    }
}

impl eframe::App for PitoceliApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        context.set_visuals(egui::Visuals::light());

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
                    ui.label(&self.status);
                });
            });
            ui.horizontal(|ui| {
                if ui.button("Open").clicked() {
                    self.load_workbook();
                }
                if ui.button("Save").clicked() {
                    self.save_workbook(false);
                }
                if ui.button("Save as…").clicked() {
                    self.save_workbook(true);
                }
                ui.separator();
                ui.label("Each worksheet is a Python DataFrame or 2D array");
            });
        });

        egui::TopBottomPanel::top("python_bar").show(context, |ui| {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Python ›");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.command)
                        .hint_text("Enter Python code…")
                        .desired_width(f32::INFINITY),
                );
                let run = ui.button("Run");
                if (response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                    || run.clicked()
                {
                    self.run_command();
                }
            });
            if !self.output.is_empty() {
                ui.add(
                    egui::Label::new(egui::RichText::new(&self.output).monospace())
                        .wrap()
                        .selectable(true),
                );
            }
        });

        let mut pending_edit: Option<(String, usize, usize, String)> = None;
        egui::TopBottomPanel::bottom("sheet_tabs").show(context, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (index, sheet) in self.sheets.iter().enumerate() {
                    if ui
                        .selectable_label(self.active_sheet == index, &sheet.name)
                        .clicked()
                    {
                        self.active_sheet = index;
                    }
                }
                if self.sheets.is_empty() {
                    ui.label("No worksheets. Create a DataFrame or 2D array in the Python bar.");
                }
            });
        });

        egui::CentralPanel::default().show(context, |ui| {
            if let Some(sheet) = self.sheets.get(self.active_sheet) {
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
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new(("worksheet", &sheet_name))
                            .striped(true)
                            .min_col_width(48.0)
                            .show(ui, |ui| {
                                ui.strong("#");
                                for column in 0..column_count {
                                    if is_dataframe {
                                        ui.strong(
                                            columns.get(column).map(value_text).unwrap_or_default(),
                                        );
                                    } else {
                                        ui.strong(column_label(column));
                                    }
                                }
                                ui.end_row();

                                for (row_index, row) in data.iter().enumerate() {
                                    ui.weak((row_index + 1).to_string());
                                    for (column_index, value) in row.iter().enumerate() {
                                        let key = (sheet_name.clone(), row_index, column_index);
                                        let cell = self
                                            .edits
                                            .entry(key.clone())
                                            .or_insert_with(|| value_text(value));
                                        let response = ui.add_sized(
                                            [112.0, 24.0],
                                            egui::TextEdit::singleline(cell)
                                                .margin(egui::vec2(4.0, 2.0)),
                                        );
                                        let value_changed = cell != &value_text(value);
                                        let enter_pressed = response.has_focus()
                                            && ui
                                                .input(|input| input.key_pressed(egui::Key::Enter));
                                        if value_changed && (response.lost_focus() || enter_pressed)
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
            }
        });

        if let Some((name, row, column, value)) = pending_edit {
            self.request(json!({
                "action": "set_cell",
                "name": name,
                "row": row,
                "column": column,
                "value": value
            }));
        }
    }
}

fn with_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    path.set_extension(extension);
    path
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        _ => value.to_string(),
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
    if std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .map(|path| {
            path.join("pitoceli-worker")
                .join("pitoceli-worker.exe")
                .is_file()
        })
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
