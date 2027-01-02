#![windows_subsystem = "windows"]
use eframe::egui;
use egui::{ScrollArea, scroll_area::ScrollBarVisibility};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread;
use std::env;
use std::path::PathBuf;
use std::fs;

fn on_data(data: &[u8], messages: &str, motd: &mut Option<String>, rules: &mut Option<String>, profile: &mut Option<(String, Option<String>)>) -> String {
    let msg = String::from_utf8_lossy(data);
    let mut returnstr: String = messages.to_owned();
    for line in msg.split("\n").collect::<Vec<_>>() {
        if line.starts_with("msg") && line.split("|").count() == 6 {
            let parts = line.split('|').collect::<Vec<_>>();
            let platform = urldecode(parts[4]);
            let timestamp = timestamp(parts[3]);
            let formatted_msg = if platform.is_empty() {
                format!("[{}] <{}>: {}", timestamp, parts[1], urldecode(parts[2]))
            } else {
                format!("[{}] ({}) <{}>: {}", timestamp, platform, parts[1], urldecode(parts[2]))
            };
            returnstr = returnstr + "\n" + &formatted_msg;
        }
        else if let Some(response) = line.strip_prefix("motd|") {
            *motd = Some(urldecode(response.trim_end_matches('\r').trim_end_matches('|')));
        } else if let Some(response) = line.strip_prefix("rules|") {
            *rules = Some(urldecode(response.trim_end_matches('\r').trim_end_matches('|')));
        } else if let Some(response) = line.strip_prefix("profile|") {
            let parts = response.trim_end_matches('\r').split('|').collect::<Vec<_>>();
            if parts.len() >= 2 {
                let bio = if parts[1].is_empty() {
                    None
                } else {
                    Some(urldecode(parts[1]))
                };
                *profile = Some((urldecode(parts[0]), bio));
            }
        }
    }
    return returnstr;
}

fn urldecode(s: &str) -> String {
    let mut res = String::new();
    let mut iter = s.chars();

    while let Some(c) = iter.next() {
        if c == '%' {
            let left = iter.next();
            let right = iter.next();
            match (left, right) {
                (Some(l), Some(r)) => {
                    let byte = u8::from_str_radix(&format!("{}{}", l, r), 16).unwrap();
                    res += &(byte as char).to_string();
                }
                _ => panic!(),
            }
        } else {
            res += &c.to_string();
        }
    }
    return res;
}


fn v7_encode(s: &str) -> String {
    let mut result = String::new();

    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{:02X}", byte));
        }
    }

    result
}

fn uploadembed(server: &str, username: &str, password: &str, path: PathBuf) -> Result<String, String> {
    let content_type = match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        _ => return Err("unsupported image format".to_string()),
    };
    let data = fs::read(&path).map_err(|e| e.to_string())?;
    if data.len() > 1024 * 1024 {
        return Err("image exceeds 1mb".to_string());
    }
    let auth = format!("V7 {}|{}|", v7_encode(username), v7_encode(password));
    let response = reqwest::blocking::Client::new()
    .post(format!("{}/embeds", server))
    .header("Authorization", auth)
    .header("Content-Type", content_type)
    .body(data)
    .send()
    .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Upload failed: HTTP {}", response.status()));
    }
    let embed_id = response.text().map_err(|e| e.to_string())?;
    Ok(format!("{}/embeds/{}", server, embed_id.trim()))
}

fn logaccount(username: &str, password: &str) {
    if let Ok(entry) = keyring::Entry::new("aurorachat", "login") {
        let _ = entry.set_password(&format!("{}\n{}", username, password));
    }
}

fn loadaccount() -> Option<(String, String)> {
    let entry = keyring::Entry::new("aurorachat", "login").ok()?;
    let saved = entry.get_password().ok()?;
    let (username, password) = saved.split_once('\n')?;

    Some((username.to_string(), password.to_string()))
}

#[cfg(windows)]
type TimeT = i64;

#[cfg(unix)]
type TimeT = std::os::raw::c_long;

unsafe extern "C" {
    fn localtime(timer: *const TimeT) -> *mut std::ffi::c_void;

    fn strftime(
        buffer: *mut std::ffi::c_char,
        maxsize: usize,
        format: *const std::ffi::c_char,
            timeptr: *const std::ffi::c_void,
    ) -> usize;
}

fn timestamp(timestamp: &str) -> String {
    let Ok(value) = timestamp.parse::<i64>() else {
        return timestamp.to_string();
    };

    let value = value as TimeT;
    let mut buffer = [0u8; 16];
    let format = b"%H:%M\0";

    unsafe {
        let timeinfo = localtime(&value);
        if timeinfo.is_null() {
            return timestamp.to_string();
        }
        let len = strftime(
            buffer.as_mut_ptr().cast(),
                           buffer.len(),
                           format.as_ptr().cast(),
                               timeinfo,
        );
        if len == 0 {
            return timestamp.to_string();
        }
        String::from_utf8_lossy(&buffer[..len]).into_owned()
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = env::args().collect();
    let server_address = args.get(1)
    .cloned()
    .unwrap_or_else(|| "144.217.26.87:7070".to_string());
    let server_host = server_address.rsplit_once(':')
    .map(|(host, _)| host)
    .unwrap_or(&server_address);
    let http_server = format!("http://{}:7080", server_host);
    println!("Connecting to {}", server_address);
    let mut stream = TcpStream::connect(&server_address).expect("Failed to connect...");

    println!("Connected!");
    println!("Welcome to AuroraChat Windows!");
    let mut buffer = [0u8; 2048];
    let mut screen: u8 = 0;

    // hello
    match stream.read(&mut buffer) {
        Ok(0) => {
            println!("Server closed the connection.");
            return Ok(());
        }
        Ok(_)=>{}
        Err(_) => {
            println!("Failed to read, Is the server down?");
            screen = 2;
        }
    }

    let _ = stream.write_all(b"platform|rust|\n");

    // spawn thread for reading
    let mut stream_clone = stream.try_clone().expect("Failed to clone stream.");
    let messages = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let motd = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let rules = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let profile = std::sync::Arc::new(std::sync::Mutex::new(None::<(String, Option<String>)>));
    let messages_thread = messages.clone();
    let motd_thread = motd.clone();
    let rules_thread = rules.clone();
    let profile_thread = profile.clone();
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        loop {
            match stream_clone.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut messages = messages_thread.lock().unwrap();
                    let mut motd = motd_thread.lock().unwrap();
                    let mut rules = rules_thread.lock().unwrap();
                    let mut profile = profile_thread.lock().unwrap();
                    let new_msg = on_data(&buf[..n], &messages, &mut motd, &mut rules, &mut profile);
                    *messages = new_msg;
                }
                Err(_) => break,
            }
        }
    });

    let mut username: String = String::new();
    let mut password: String = String::new();
    if let Some((saved_user, saved_pass)) = loadaccount() {
        username = saved_user;
        password = saved_pass;
        let _ = stream.write_all(
            format!("login|{}|{}|\njoin|general|\nhistory|\n", username, password).as_bytes()
        );
        screen = 1;
    }
    let mut message: String = String::new();
    let mut channel: String = "general".to_string();
    let iconbyte = include_bytes!("../assets/auc.png");
    let icon = image::load_from_memory(iconbyte).expect("failed to load icon").to_rgba8();
    let (width, height) = icon.dimensions();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(egui::IconData {rgba: icon.into_raw(), width, height,}), ..Default::default()
    };
    let (upload_tx, upload_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let mut uploading = false;
    let mut upload_status = String::new();
    let mut motdsee = false;
    let mut rulesee = false;
    let mut motdread = String::new();
    let mut ruleread = String::new();
    let mut profilesee = false;
    let mut profileload = false;
    let mut googprofile = String::new();
    let mut bio = None::<String>;
    eframe::run_ui_native("AuroraChat Windows", options, move |ctx, _frame| {
        ctx.set_visuals(egui::Visuals::dark());
        egui_extras::install_image_loaders(ctx);
        if let Some(response) = motd.lock().unwrap().take() {
            motdread = response;
        }
        if let Some(response) = rules.lock().unwrap().take() {
            ruleread = response;
        }
        if let Some((name, response_bio)) = profile.lock().unwrap().take() {
            googprofile = name;
            bio = response_bio;
            profileload = false;
        }
        if (motdsee && motdread  == "loading") || (rulesee && ruleread == "loading") || profileload {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if screen == 0 {
                ui.heading("login/signup");
                ui.add(egui::TextEdit::singleline(&mut username).desired_width(256.0).hint_text("Username"));
                ui.add(egui::TextEdit::singleline(&mut password).desired_width(256.0).hint_text("Password").password(true));
                ui.horizontal(|ui| {
                    if ui.button("Log In").clicked() {
                        logaccount(&username, &password);
                        let _ = stream.write_all(&format!("login|{}|{}|\njoin|general|\nhistory|\n", username, password).into_bytes());
                        screen = 1
                    }
                    if ui.button("Sign Up").clicked() {
                        logaccount(&username, &password);
                        let _ = stream.write_all(&format!("register|{}|{}|\njoin|general|\nhistory|\n", username, password).into_bytes());
                        screen = 1
                    }
                });
            } else if screen == 1 {
                if let Ok(result) = upload_rx.try_recv() {
                    uploading = false;
                    match result {
                        Ok(url) => {
                            let _ = stream.write_all(format!("msg|{}\n", url).as_bytes());
                            upload_status = "uploaded".to_string();
                        }
                        Err(error) => {
                            upload_status = error;
                        }
                    }
                }
                ui.horizontal(|ui| {
                    ui.heading("#");
                    let textedit = ui.add(egui::TextEdit::singleline(&mut channel).desired_width(256.0));

                    if ui.add_enabled(!uploading, egui::Button::new("Upload Image")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "gif"])
                            .pick_file()
                            {
                                let tx = upload_tx.clone();
                                let server = http_server.clone();
                                let user = username.clone();
                                let pass = password.clone();
                                uploading = true;
                                upload_status = "uploading".to_string();
                                thread::spawn(move || {
                                    let result = uploadembed(&server, &user, &pass, path);
                                    let _ = tx.send(result);
                                });
                            }
                    }
                    if uploading {
                        ui.spinner();
                    }
                    if !motdsee && !rulesee && !profilesee {
                        if ui.button("motd").clicked() {
                            *motd.lock().unwrap() = None;
                            motdread = "loading".to_string();
                            motdsee = true;
                            let _ = stream.write_all(b"motd|\n");
                        }
                        if ui.button("rules").clicked() {
                            *rules.lock().unwrap() = None;
                            ruleread = "loading".to_string();
                            rulesee = true;
                            let _ = stream.write_all(b"rules|\n");
                        }
                    }
                    if textedit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && channel != "" {
                        // change channel
                        let _ = stream.write_all(b"part|\n");
                        *messages.lock().unwrap() = String::new();
                        let _ = stream.write_all(&format!("join|{}|\nhistory|", channel).into_bytes());
                    }
                });
                if motdsee || rulesee || profilesee {
                    ui.horizontal(|ui| {
                        ui.heading(if motdsee { "motd" } else if rulesee { "rules" } else { &googprofile });
                        if ui.button("back").clicked() {
                            motdsee = false;
                            rulesee = false;
                            profilesee = false;
                        }
                    });
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.label(if motdsee { &motdread } else if rulesee { &ruleread } else { "" });
                        if profilesee {
                        if profileload {
                            ui.spinner();
                            ui.label("loading");
                        } else {
                            ui.label(bio.as_deref().unwrap_or("no bio"));
                        }
                        }
                    });
                } else {
                let input_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 2.0;
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .max_height(ui.available_height() - input_height)
                    .scroll_bar_visibility(ScrollBarVisibility::default())
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.with_layout(
                            egui::Layout::top_down(egui::Align::LEFT).with_cross_justify(true),
                            |ui| {
                                let message_text = messages.lock().unwrap().clone();
                                for line in message_text.lines() {
                                    let mut profileclick = None::<String>;
                                    if let Some((sender, content)) = line.split_once(": ") {
                                        let senderinfo = sender.rsplit_once('<').and_then(|(prefix, name)| {name.strip_suffix('>').map(|name|(prefix, name))});
                                        if (content.starts_with("http://") || content.starts_with("https://")) && content.contains("/embeds/")
                                        {
                                            ui.add_space(8.0);
                                            ui.group(|ui| {
                                                ui.vertical(|ui| {
                                                    if let Some((prefix, name)) = senderinfo {
                                                        ui.horizontal(|ui| {
                                                            ui.label(prefix);
                                                            if ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(format!("<{}>", name))
                                                                    .color(egui::Color32::WHITE)
                                                                ).sense(egui::Sense::click())
                                                            ).clicked() {
                                                                profileclick = Some(name.to_string());
                                                            }
                                                        });
                                                    } else {
                                                        ui.label(sender);
                                                    }
                                                    ui.add_space(4.0);
                                                    let image_url = format!("{content}?format=embed.gif");
                                                    ui.add(
                                                        egui::Image::new(image_url)
                                                        .fit_to_original_size(1.0)
                                                        .max_size(egui::vec2(700.0, 600.0))
                                                    );
                                                });
                                            });
                                            ui.add_space(8.0);
                                        } else {
                                            if let Some((prefix, name)) = senderinfo {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 0.0;
                                                    ui.label(prefix);
                                                    if ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(format!("<{}>", name))
                                                            .color(egui::Color32::WHITE)
                                                        ).sense(egui::Sense::click())
                                                    ).clicked() {
                                                        profileclick = Some(name.to_string());
                                                    }
                                                    ui.label(": ");
                                                    ui.label(content);
                                                });
                                            } else {
                                                ui.colored_label(egui::Color32::WHITE, line);
                                            }
                                        }
                                    } else {
                                        ui.colored_label(egui::Color32::WHITE, line);
                                    }
                                    if let Some(name) = profileclick {
                                        *profile.lock().unwrap() = None;
                                        googprofile = name.clone();
                                        bio = None;
                                        profileload = true;
                                        profilesee = true;
                                        let _ = stream.write_all(
                                            format!("profile|getbio|{}|\n", name).as_bytes()
                                        );
                                    }
                                }
                            },
                        );
                    });

                let textedit = ui.add(egui::TextEdit::singleline(&mut message).desired_width(f32::INFINITY));
                if textedit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !message.is_empty() {
                    let _ = stream.write_all(format!("msg|{}", message).as_bytes());
                    message.clear();
                }}
            } else if screen == 2 {
                ui.heading("error reading server data");
                ui.label("the server may be down or unreachable.");
                ui.label("you can connect to a custom server by including the server's ip as an argument in the command line:\n");
                ui.code("aurorachat-windows.exe (server ip here):7070");
            }
        });
    })
}
