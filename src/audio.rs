//! WASAPI 音频路由引擎：
//! 源设备（扬声器/耳机）以 Loopback 方式采集系统声音，
//! 再实时渲染到目标设备（如 VB-CABLE Input 虚拟声卡播放端）。
//! 对方应用在麦克风列表里选择 VB-CABLE Output 即可收到声音。

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};

pub struct RouterHandle {
    pub stop: Arc<AtomicBool>,
    pub active: Arc<AtomicBool>,
}

pub fn start(
    source_id: String,
    target_id: String,
    gain: Arc<Mutex<f32>>,
    meter: Arc<Mutex<(f32, f32)>>,
    log: Arc<Mutex<Vec<String>>>,
) -> RouterHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let active = Arc::new(AtomicBool::new(true));
    let stop_t = stop.clone();
    let active_t = active.clone();

    thread::spawn(move || {
        let result = run(&source_id, &target_id, &gain, &meter, &log, &stop_t);
        if let Err(e) = result {
            push_log(&log, format!("路由线程错误：{e}"));
        }
        active_t.store(false, Ordering::SeqCst);
    });

    RouterHandle { stop, active }
}

fn push_log(log: &Arc<Mutex<Vec<String>>>, msg: impl Into<String>) {
    if let Ok(mut l) = log.lock() {
        l.push(msg.into());
        if l.len() > 200 {
            let drain = l.len() - 200;
            l.drain(0..drain);
        }
    }
}

fn run(
    source_id: &str,
    target_id: &str,
    gain: &Arc<Mutex<f32>>,
    meter: &Arc<Mutex<(f32, f32)>>,
    log: &Arc<Mutex<Vec<String>>>,
    stop: &AtomicBool,
) -> windows::core::Result<()> {
    unsafe {
        // 线程内独立初始化 COM；若已被 UI 线程初始化也无妨。
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

        let src_h = windows::core::HSTRING::from(source_id);
        let tgt_h = windows::core::HSTRING::from(target_id);
        let src_dev: IMMDevice = enumerator.GetDevice(windows::core::PCWSTR(src_h.as_ptr()))?;
        let tgt_dev: IMMDevice = enumerator.GetDevice(windows::core::PCWSTR(tgt_h.as_ptr()))?;

        let src_client: IAudioClient = src_dev.Activate::<IAudioClient>(CLSCTX_ALL, None)?;
        let tgt_client: IAudioClient = tgt_dev.Activate::<IAudioClient>(CLSCTX_ALL, None)?;

        // Loopback 采集必须使用源端点的混合格式。
        let mix = src_client.GetMixFormat()?;
        let fmt = &*mix;
        let channels = fmt.nChannels as usize;
        let rate = fmt.nSamplesPerSec as usize;
        if channels == 0 || rate == 0 {
            CoTaskMemFree(Some(mix as *const c_void));
            return Err(windows::core::Error::from(windows::core::HRESULT(
                0x80070057u32 as i32,
            )));
        }

        src_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            0,
            0,
            mix,
            None,
        )?;

        // 目标端允许引擎自动重采样/格式转换，直接使用源格式初始化。
        tgt_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            0,
            0,
            mix,
            None,
        )?;

        CoTaskMemFree(Some(mix as *const c_void));

        let capture: IAudioCaptureClient = src_client.GetService()?;
        let render: IAudioRenderClient = tgt_client.GetService()?;

        src_client.Start()?;
        tgt_client.Start()?;
        push_log(log, "路由已启动，正在采集系统声音并输出到目标设备。");

        let mut queue: VecDeque<f32> = VecDeque::with_capacity(rate * channels * 2);
        let max_queue = rate * channels * 2; // 最多缓存 2 秒
        let prebuffer = (rate * channels) / 50; // 预缓冲 20ms
        let mut primed = false;
        let mut src_rms = 0.0f32;
        let mut tgt_rms = 0.0f32;

        while !stop.load(Ordering::SeqCst) {
            // 1) 采集 loopback 数据包
            loop {
                let packet_len = match capture.GetNextPacketSize() {
                    Ok(p) => p,
                    Err(_) => break,
                };
                if packet_len == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }
                let sample_count = num_frames as usize * channels;
                if !data.is_null() && sample_count > 0 {
                    let samples = std::slice::from_raw_parts(data as *const f32, sample_count);
                    let sum_sq: f32 = samples.iter().map(|x| x * x).sum();
                    src_rms = (sum_sq / sample_count as f32).sqrt();
                    queue.extend(samples.iter().copied());
                    while queue.len() > max_queue {
                        queue.pop_front();
                    }
                }
                let _ = capture.ReleaseBuffer(num_frames);
            }

            // 2) 渲染到目标设备
            let padding = tgt_client.GetCurrentPadding().unwrap_or(0);
            let buffer_size = tgt_client.GetBufferSize().unwrap_or(0);
            let free_frames = buffer_size.saturating_sub(padding) as usize;

            if !primed && queue.len() >= prebuffer {
                primed = true;
            }

            if primed && free_frames > 0 && !queue.is_empty() {
                let want_samples = free_frames * channels;
                let mut avail = queue.len().min(want_samples);
                avail = (avail / channels) * channels;
                if avail > 0 {
                    let frames = (avail / channels) as u32;
                    if let Ok(out) = render.GetBuffer(frames) {
                        if !out.is_null() {
                            let g = gain.lock().map(|x| *x).unwrap_or(1.0);
                            let dst = std::slice::from_raw_parts_mut(out as *mut f32, avail);
                            let mut sum_sq = 0.0f32;
                            for slot in dst.iter_mut() {
                                let v = queue.pop_front().unwrap_or(0.0) * g;
                                let v = v.clamp(-1.0, 1.0);
                                *slot = v;
                                sum_sq += v * v;
                            }
                            tgt_rms = (sum_sq / avail as f32).sqrt();
                            let _ = render.ReleaseBuffer(frames, 0);
                        }
                    }
                }
            }

            if let Ok(mut m) = meter.lock() {
                *m = (src_rms, tgt_rms);
            }
            thread::sleep(Duration::from_millis(2));
        }

        let _ = src_client.Stop();
        let _ = tgt_client.Stop();
        push_log(log, "路由已停止。");
        Ok(())
    }
}
