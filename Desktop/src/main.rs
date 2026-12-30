#![cfg_attr(all(windows, not(feature = "console")), windows_subsystem = "windows")]

mod app;
mod control;
mod encoder;
mod transport;

use anyhow::Result;
use app::ui_bridge::{run_slint_ui, UiBridgeState};
use clap::{Parser, ValueEnum};
use control::device::GpDriver;
use control::ioctl::{encode_name, GpAddDisplayRequest, GP_MAX_DISPLAYS};
use control::session::SessionManager;
use encoder::color::ColorSpace;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use transport::mdns::{advertise_service, detect_local_ip};
use transport::udp_bus::UdpBus;

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ColorSpaceArg {
    Bt601,
    Bt709,
    Bt601Full,
    Bt709Full,
}

impl From<ColorSpaceArg> for ColorSpace {
    fn from(v: ColorSpaceArg) -> Self {
        match v {
            ColorSpaceArg::Bt601 => ColorSpace::Bt601Limited,
            ColorSpaceArg::Bt709 => ColorSpace::Bt709Limited,
            ColorSpaceArg::Bt601Full => ColorSpace::Bt601Full,
            ColorSpaceArg::Bt709Full => ColorSpace::Bt709Full,
        }
    }
}

#[derive(Parser)]
#[command(name = "floatscreen", about = "FloatScreen single-UDP-port host")]
struct Args {
    #[arg(long, default_value = "0.0.0.0:5000")]
    bind: SocketAddr,
    #[arg(long)]
    advertise_ip: Option<String>,
    #[arg(long, default_value_t = 10)]
    gop_p_frames: u32,
    #[arg(long, default_value_t = 2_500_000)]
    bitrate_bps: u32,
    #[arg(long, value_enum, default_value = "bt601")]
    color_space: ColorSpaceArg,
    #[arg(long)]
    no_gui: bool,
    /// Start silently hidden in system tray (for Windows startup / installer)
    #[arg(long)]
    background: bool,
}

fn print_help() {
    println!();
    println!("FloatScreen CLI Commands:");
    println!("  list                         List all virtual displays and status");
    println!("  add <name> [w] [h] [fps]     Add a new display (default: 1280 720 30)");
    println!("  update <name> <w> <h> <fps>  Update resolution and refresh rate");
    println!("  on <name> [client_id]        Start streaming display (default client_id: 1)");
    println!("  off <name>                   Stop streaming and power off display");
    println!("  idr <name>                   Force an IDR (keyframe) on active stream");
    println!("  remove <name>                Stop and remove a display");
    println!("  remove-all                   Stop all streams, power off, and remove all");
    println!("  help | ?                     Show this help menu");
    println!("  exit | quit                  Gracefully stop all displays and exit");
    println!();
}

fn main() -> Result<()> {
    let args = Args::parse();
    let rt = Arc::new(tokio::runtime::Runtime::new()?);

    let adv_ip = args
        .advertise_ip
        .or_else(detect_local_ip)
        .unwrap_or_else(|| "127.0.0.1".to_string());

    let _mdns = match advertise_service("FloatScreenPC", args.bind.port(), &adv_ip) {
        Ok(d) => Some(d),
        Err(e) => {
            eprintln!("[mdns] warning: failed to advertise service: {e:#}");
            None
        }
    };

    let (bus, sink) = rt.block_on(UdpBus::bind(args.bind))?;
    let bus = Arc::new(bus);

    let drv = Arc::new(GpDriver::open()?);
    let mgr = Arc::new(SessionManager::new(
        drv,
        sink,
        args.gop_p_frames,
        args.color_space.into(),
        args.bitrate_bps,
    ));

    let bus_rx = bus.clone();
    let mgr_rx = mgr.clone();
    rt.spawn(async move {
        if let Err(e) = bus_rx.run_recv_loop(mgr_rx).await {
            eprintln!("[udp] receive loop error: {e:#}");
        }
    });

    // 1) Normal GUI mode OR --background (starts hidden in tray with the exact same UI)
    if !args.no_gui {
        let ui_state = Arc::new(Mutex::new(UiBridgeState::new(adv_ip.clone())));
        return run_slint_ui(rt, mgr, bus, ui_state, args.background);
    }

    // 2) Interactive CLI mode (--no-gui)
    println!(
        "FloatScreen UDP ready on {} (mDNS IP: {})",
        args.bind, adv_ip
    );
    println!("Encoder priority: GPU Hardware -> Intel Hardware -> Software (OpenH264)");
    println!("Type 'help' or '?' to view all commands.");

    let mut line = String::new();
    loop {
        print!("floatscreen> ");
        io::stdout().flush()?;
        line.clear();
        if io::stdin().read_line(&mut line)? == 0 {
            break;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        let cmd = parts[0].to_lowercase();
        let res: Result<()> = match cmd.as_str() {
            "exit" | "quit" => break,
            "help" | "?" => {
                print_help();
                Ok(())
            }
            "list" => {
                let resp = mgr.drv.list_displays()?;
                let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
                println!("Active displays: {count}");
                for i in 0..count {
                    if let Some(it) = resp.read_info(i) {
                        println!(
                            "  [{}] '{}' {}x{}@{}Hz active={} power={} frames={}",
                            it.slot_index,
                            it.name,
                            it.width,
                            it.height,
                            it.refresh_rate,
                            it.is_active,
                            it.is_powered_on,
                            it.frame_counter
                        );
                    }
                }
                Ok(())
            }
            "add" => {
                if parts.len() < 2 {
                    println!("Usage: add <name> [w] [h] [fps]");
                    Ok(())
                } else {
                    let width: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(1280);
                    let height: u32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(720);
                    let fps: u32 = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(30);

                    let mut req = GpAddDisplayRequest::default();
                    req.client_pid = mgr.pid;
                    req.name = encode_name(parts[1]);
                    req.width = width;
                    req.height = height;
                    req.refresh_rate = fps;
                    mgr.drv.add_display(&req)?;
                    println!("Added '{}' ({width}x{height}@{fps}Hz)", parts[1]);
                    Ok(())
                }
            }
            "update" => {
                if parts.len() < 5 {
                    println!("Usage: update <name> <w> <h> <fps>");
                    Ok(())
                } else {
                    match (
                        parts[2].parse::<u32>(),
                        parts[3].parse::<u32>(),
                        parts[4].parse::<u32>(),
                    ) {
                        (Ok(w), Ok(h), Ok(fps)) => {
                            mgr.drv.update_display(parts[1], w, h, fps)?;
                            println!("Updated '{}' to {w}x{h}@{fps}Hz", parts[1]);
                            Ok(())
                        }
                        _ => {
                            println!("Error: width, height, and fps must be valid positive integers.");
                            Ok(())
                        }
                    }
                }
            }
            "on" => {
                if parts.len() < 2 {
                    println!("Usage: on <name> [client_id]");
                    Ok(())
                } else {
                    let client_id: u8 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
                    mgr.turn_on(parts[1], client_id)?;
                    bus.notify_stream_started(&mgr, client_id, parts[1]);
                    println!("ON '{}' (client_id={client_id})", parts[1]);
                    Ok(())
                }
            }
            "off" => {
                if parts.len() < 2 {
                    println!("Usage: off <name>");
                    Ok(())
                } else {
                    mgr.turn_off(parts[1], true)?;
                    bus.notify_stream_stopped(Some(parts[1].to_string()), "cli_off");
                    println!("OFF '{}'", parts[1]);
                    Ok(())
                }
            }
            "idr" => {
                if parts.len() < 2 {
                    println!("Usage: idr <name>");
                    Ok(())
                } else {
                    mgr.request_idr(parts[1]);
                    println!("Requested IDR for '{}'", parts[1]);
                    Ok(())
                }
            }
            "remove" => {
                if parts.len() < 2 {
                    println!("Usage: remove <name>");
                    Ok(())
                } else {
                    let _ = mgr.turn_off(parts[1], true);
                    mgr.drv.remove_display(parts[1])?;
                    bus.notify_stream_stopped(Some(parts[1].to_string()), "cli_removed");
                    println!("Removed '{}'", parts[1]);
                    Ok(())
                }
            }
            "remove-all" => {
                mgr.shutdown_all(true);
                mgr.drv.remove_all()?;
                bus.notify_stream_stopped(None, "remove_all");
                println!("Removed all displays");
                Ok(())
            }
            _ => {
                println!(
                    "Unknown command '{}'. Type 'help' or '?' for available commands.",
                    parts[0]
                );
                Ok(())
            }
        };

        if let Err(e) = res {
            eprintln!("Error: {e:#}");
        }
    }

    println!("Shutting down FloatScreen...");
    bus.notify_peer_crashed("host_shutdown");
    rt.block_on(tokio::time::sleep(std::time::Duration::from_millis(150)));
    mgr.shutdown_all(true);
    Ok(())
}
