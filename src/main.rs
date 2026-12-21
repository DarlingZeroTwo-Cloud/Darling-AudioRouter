//! Darling AudioRouter
//! 把电脑系统声音通过虚拟声卡（VB-CABLE / Voicemeeter）路由成麦克风输入。
//! 纯 Rust + egui，Windows 便携单文件。

#![windows_subsystem = "windows"]

mod audio;
mod devices;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui;
use serde::{Deserialize, Serialize};

use devices::AudioDevice;

#[derive(Serialize, Deserialize, Default, Clone)]
struct Config {
    src_id: String,
    tgt_id: String,
    gain: f32,
}

struct App {
    devices: Vec<AudioDevice>,
    src: usize,
    tgt: usize,
    running: bool,
    gain: f32,
    gain_arc: Arc<Mutex<f32>>,
    meter: Arc<Mutex<(f32, f32)>>,
    log: Arc<Mutex<Vec<String>>>,
    active: Arc<AtomicBool>,
    stop: Option<Arc<AtomicBool>>,
    config_path: PathBuf,
    status: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // 加载 Windows 自带中文字体，避免方块字。
        let mut fonts = egui::FontDefinitions::default();
        if let Ok(data) = fs::read(r"C:\Windows\Fonts\msyh.ttc") {
            fonts
                .font_data
                .insert("msyh".to_owned(), egui::FontData::from_owned(data));
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .insert(0, "msyh".to_owned());
            fonts
                .families
                .get_mut(&egui::FontFamily::Monospace)
                .unwrap()
                .push("msyh".to_owned());
        }
        cc.egui_ctx.set_fonts(fonts);

        let config_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("config.json")))
            .unwrap_or_else(|| PathBuf::from("config.json"));

        let cfg: Config = fs::read_to_string(&config_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let mut app = App {
            devices: Vec::new(),
            src: 0,
            tgt: 0,
            running: false,
            gain: if cfg.gain > 0.0 { cfg.gain } else { 1.0 },
            gain_arc: Arc::new(Mutex::new(1.0)),
            meter: Arc::new(Mutex::new((0.0, 0.0))),
            log: Arc::new(Mutex::new(Vec::new())),
            active: Arc::new(AtomicBool::new(false)),
            stop: None,
            config_path,
            status: "未启动".to_owned(),
        };
        app.refresh_devices();
        app.select_saved(&cfg.src_id, &cfg.tgt_id);
        *app.gain_arc.lock().unwrap() = app.gain;
        app.push_log("就绪。先安装 VB-CABLE 虚拟声卡，再选择源设备与目标设备。");
        app
    }

    fn push_log(&self, msg: impl Into<String>) {
        if let Ok(mut l) = self.log.lock() {
            l.push(msg.into());
            if l.len() > 200 {
                let drain = l.len() - 200;
                l.drain(0..drain);
            }
        }
    }

    fn refresh_devices(&mut self) {
        self.devices = devices::list_render_devices();
        if self.devices.is_empty() {
            self.status = "未枚举到音频设备（请确认在 Windows 上运行）".to_owned();
        } else {
            self.status = format!("已枚举 {} 个播放端点", self.devices.len());
        }
    }

    fn select_saved(&mut self, src_id: &str, tgt_id: &str) {
        if let Some(i) = self.devices.iter().position(|d| d.id == src_id) {
            self.src = i;
        }
        if let Some(i) = self.devices.iter().position(|d| d.id == tgt_id) {
            self.tgt = i;
        }
    }

    fn save_config(&self) {
        let cfg = Config {
            src_id: self.devices.get(self.src).map(|d| d.id.clone()).unwrap_or_default(),
            tgt_id: self.devices.get(self.tgt).map(|d| d.id.clone()).unwrap_or_default(),
            gain: self.gain,
        };
        let _ = fs::write(&self.config_path, serde_json::to_string_pretty(&cfg).unwrap_or_default());
    }

    fn start_router(&mut self) {
        if self.running {
            return;
        }
        let Some(src) = self.devices.get(self.src).cloned() else {
            self.push_log("请先选择源设备（电脑声音输出）。");
            return;
        };
        let Some(tgt) = self.devices.get(self.tgt).cloned() else {
            self.push_log("请先选择目标设备（虚拟声卡播放端，如 VB-CABLE Input）。");
            return;
        };

        self.gain_arc = Arc::new(Mutex::new(self.gain));
        self.meter = Arc::new(Mutex::new((0.0, 0.0)));
        self.log = Arc::new(Mutex::new(Vec::new()));

        let handle = audio::start(
            src.id,
            tgt.id,
            self.gain_arc.clone(),
            self.meter.clone(),
            self.log.clone(),
        );
        self.stop = Some(handle.stop);
        self.active = handle.active;
        self.running = true;
        self.status = format!("路由中：{} → {}", src.name, tgt.name);
        self.save_config();
    }

    fn stop_router(&mut self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::SeqCst);
        }
        self.running = false;
        self.status = "正在停止…".to_owned();
        self.save_config();
    }

    fn open_url(url: &str) {
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", url])
                .spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = url;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 线程异常退出时同步按钮状态。
        if self.running && !self.active.load(Ordering::SeqCst) {
            self.running = false;
            self.status = "路由已停止（线程退出，详见日志）".to_owned();
        }
        if self.running {
            if let Ok(mut g) = self.gain_arc.lock() {
                *g = self.gain;
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Darling AudioRouter 音频路由");
            ui.label("把电脑声音（游戏/音乐/视频）实时送到虚拟声卡，对方在麦克风列表即可听到。");
            ui.separator();

            // 设备选择
            ui.group(|ui| {
                ui.label("① 选择设备");
                ui.horizontal(|ui| {
                    ui.label("源设备（系统声音）：");
                    let src_text = self
                        .devices
                        .get(self.src)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "未选择".to_owned());
                    egui::ComboBox::from_id_salt("src_combo")
                        .selected_text(src_text)
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            for (i, d) in self.devices.iter().enumerate() {
                                ui.selectable_value(&mut self.src, i, &d.name);
                            }
                        });
                    if ui.button("刷新").clicked() {
                        self.refresh_devices();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("目标设备（虚拟声卡）：");
                    let tgt_text = self
                        .devices
                        .get(self.tgt)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "未选择".to_owned());
                    egui::ComboBox::from_id_salt("tgt_combo")
                        .selected_text(tgt_text)
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            for (i, d) in self.devices.iter().enumerate() {
                                ui.selectable_value(&mut self.tgt, i, &d.name);
                            }
                        });
                });
                ui.label("提示：目标选 VB-CABLE Input / Voicemeeter Input；对方麦克风选对应的 Output。");
            });

            ui.add_space(6.0);

            // 控制
            ui.group(|ui| {
                ui.label("② 控制");
                ui.horizontal(|ui| {
                    if !self.running {
                        if ui.button("▶ 开始路由").clicked() {
                            self.start_router();
                        }
                    } else if ui.button("■ 停止").clicked() {
                        self.stop_router();
                    }
                    ui.label(&self.status);
                });
                ui.horizontal(|ui| {
                    ui.label("音量增益：");
                    ui.add(egui::Slider::new(&mut self.gain, 0.0..=2.0).text("倍"));
                });
                let (src_m, tgt_m) = self.meter.lock().map(|m| *m).unwrap_or((0.0, 0.0));
                ui.horizontal(|ui| {
                    ui.label("源电平：");
                    ui.add(egui::ProgressBar::new((src_m * 2.5).clamp(0.0, 1.0)).desired_width(260.0));
                });
                ui.horizontal(|ui| {
                    ui.label("输出电平：");
                    ui.add(egui::ProgressBar::new((tgt_m * 2.5).clamp(0.0, 1.0)).desired_width(260.0));
                });
            });

            ui.add_space(6.0);

            // 说明
            ui.group(|ui| {
                ui.label("③ 使用说明（首次使用）");
                ui.label("1. 安装免费虚拟声卡 VB-CABLE（签名驱动，安装后重启一次）：");
                ui.hyperlink_to("https://vb-audio.com/Cable/", "https://vb-audio.com/Cable/");
                if ui.button("打开 VB-CABLE 官网").clicked() {
                    Self::open_url("https://vb-audio.com/Cable/");
                }
                ui.label("2. 源设备选正在发声的扬声器/耳机；目标设备选 CABLE Input（VB-CABLE）。");
                ui.label("3. 点“开始路由”，在 QQ/微信/OBS/游戏的麦克风输入里选 CABLE Output。");
                ui.label("4. 想同时自己听，可在 VB-CABLE 控制面板或 Windows 声音设置里开启“侦听此设备”。");
                let tgt_name = self.devices.get(self.tgt).map(|d| d.name.to_lowercase()).unwrap_or_default();
                if tgt_name.contains("cable") || tgt_name.contains("voicemeeter") {
                    ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "已检测到虚拟声卡设备。");
                } else if !self.devices.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(230, 180, 80), "未检测到 VB-CABLE/Voicemeeter，目标列表里可能没有虚拟声卡。");
                }
            });

            ui.add_space(6.0);

            // 日志
            ui.group(|ui| {
                ui.label("日志");
                egui::ScrollArea::vertical()
                    .max_height(170.0)
                    .show(ui, |ui| {
                        if let Ok(log) = self.log.lock() {
                            for line in log.iter() {
                                ui.label(line);
                            }
                        }
                    });
            });
        });

        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([800.0, 720.0])
            .with_min_inner_size([700.0, 600.0])
            .with_title("Darling AudioRouter 音频路由"),
        ..Default::default()
    };
    eframe::run_native(
        "Darling AudioRouter",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
