//! All SAPI interfaces live and die inside the creating worker's apartment.
//! No shared recognizer, URI, cloud SDK, file stream or saved recognition log.
use super::{Choice, Devices, Mailbox, desktop_token, unambiguous};
use anyhow::{Result, ensure};
use std::{
    ptr::null,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Media::{
            Audio::{HWAVEIN, WAVEINCAPSW, waveInGetDevCapsW, waveInGetNumDevs, waveInMessage},
            Multimedia::{DRV_QUERYFUNCTIONINSTANCEID, DRV_QUERYFUNCTIONINSTANCEIDSIZE},
            Speech::*,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
    },
    core::{IUnknown, Interface, PCWSTR, PWSTR, w},
};

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self> {
        // SAFETY: balanced once on this thread, after all local COM objects.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// SAFETY: p is the owned result of a SAPI string-returning method.
unsafe fn text(p: PWSTR) -> Result<String> {
    ensure!(!p.is_null(), "Missing SAPI text");
    unsafe {
        let result = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(result?)
    }
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 128 && !s.chars().any(char::is_control)
}

fn token_info(token: &ISpObjectToken) -> Result<Choice> {
    // SAFETY: the input token remains alive in the current apartment.
    unsafe {
        let id = text(token.GetId()?)?;
        let attr = token.OpenKey(w!("Attributes"))?;
        let vendor = text(attr.GetStringValue(w!("Vendor"))?)?;
        ensure!(desktop_token(&id, &vendor), "Unsupported recognizer");
        let name = text(token.GetStringValue(PCWSTR::null())?)?;
        ensure!(label(&name), "Missing recognizer label");
        Ok(Choice {
            id,
            name,
            ordinal: 0,
        })
    }
}
fn engines() -> Result<Vec<(Choice, ISpObjectToken)>> {
    // SAFETY: installed-token enumeration only, no default engine activation.
    unsafe {
        let cat: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_INPROC_SERVER)?;
        cat.SetId(SPCAT_RECOGNIZERS, false)?;
        let all = cat.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
        let mut count = 0;
        all.GetCount(&mut count)?;
        ensure!(count <= 256, "Too many installed recognizers");
        Ok((0..count)
            .filter_map(|i| {
                let token = all.Item(i).ok()?;
                Some((token_info(&token).ok()?, token))
            })
            .collect())
    }
}

fn input(ordinal: u32) -> Option<Choice> {
    // SAFETY: the WinMM function-instance queries take device indices cast to
    // HWAVEIN, not open capture handles. Both buffers cover the passed byte size.
    unsafe {
        let mut caps = WAVEINCAPSW::default();
        if waveInGetDevCapsW(ordinal as usize, &mut caps, size_of::<WAVEINCAPSW>() as u32) != 0 {
            return None;
        }
        let raw = caps.szPname;
        let name = String::from_utf16(&raw[..raw.iter().position(|v| *v == 0)?]).ok()?;
        if !label(&name) {
            return None;
        }
        let dev = HWAVEIN(ordinal as usize as *mut _);
        let mut bytes = 0u32;
        if waveInMessage(
            Some(dev),
            DRV_QUERYFUNCTIONINSTANCEIDSIZE,
            Some((&raw mut bytes) as usize),
            None,
        ) != 0
            || !(4..=4096).contains(&bytes)
            || bytes % 2 != 0
        {
            return None;
        }
        let mut guid = vec![0u16; bytes as usize / 2];
        if waveInMessage(
            Some(dev),
            DRV_QUERYFUNCTIONINSTANCEID,
            Some(guid.as_mut_ptr() as usize),
            Some(bytes as usize),
        ) != 0
        {
            return None;
        }
        let id = String::from_utf16(&guid[..guid.iter().position(|v| *v == 0)?]).ok()?;
        (!id.is_empty()).then_some(Choice { id, name, ordinal })
    }
}
fn inputs() -> Result<Vec<Choice>> {
    let count = unsafe { waveInGetNumDevs() };
    ensure!(count <= 256, "Too many audio inputs");
    Ok((0..count).filter_map(input).collect())
}
fn unique(list: Vec<Choice>) -> Vec<Choice> {
    list.iter()
        .filter(|c| unambiguous(&list, c))
        .cloned()
        .collect()
}
pub(super) fn devices() -> Result<Devices> {
    let _apt = Apartment::enter()?;
    Ok(Devices {
        engines: unique(engines()?.into_iter().map(|(c, _)| c).collect()),
        inputs: unique(inputs()?),
    })
}

struct Active(ISpRecognizer);
impl Drop for Active {
    fn drop(&mut self) {
        // SAFETY: same apartment, before releasing the in-process recognizer.
        let _ = unsafe { self.0.SetRecoState(SPRST_INACTIVE_WITH_PURGE) };
    }
}

fn event(ctx: &ISpRecoContext, mail: &Mailbox) -> Result<bool> {
    // SAFETY: GetEvents transfers ownership of each SPEVENT parameter.
    // Mirror SpClearEvent for every pointer kind, even on rejected events.
    unsafe {
        let mut ev = SPEVENT::default();
        let mut n = 0;
        ctx.GetEvents(1, &mut ev, &mut n)?;
        if n == 0 {
            return Ok(false);
        }
        let code = SPEVENTENUM(ev._bitfield & 0xffff);
        let kind = SPEVENTLPARAMTYPE((ev._bitfield as u32 >> 16) as i32);
        let ptr = ev.lParam.0 as *mut std::ffi::c_void;
        if !ptr.is_null() {
            match kind {
                SPET_LPARAM_IS_OBJECT | SPET_LPARAM_IS_TOKEN => {
                    let obj = IUnknown::from_raw(ptr);
                    if kind == SPET_LPARAM_IS_OBJECT && code == SPEI_RECOGNITION {
                        let result: ISpRecoResult = obj.cast()?;
                        let mut phrase = PWSTR::null();
                        result.GetText(0, u32::MAX, true, &mut phrase, None)?;
                        mail.publish(text(phrase)?);
                    }
                }
                SPET_LPARAM_IS_STRING | SPET_LPARAM_IS_POINTER => CoTaskMemFree(Some(ptr)),
                _ => {}
            }
        }
        ensure!(code != SPEI_END_SR_STREAM, "Speech input ended");
        Ok(true)
    }
}

pub(super) fn run(engine: Choice, mic: Choice, mail: &Mailbox) -> Result<()> {
    let _apt = Apartment::enter()?;
    let cancelled = || mail.stop.load(Ordering::Acquire);
    let list = engines()?;
    let choices = list.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>();
    ensure!(unambiguous(&choices, &engine), "Recognizer changed");
    let (_, token) = list
        .into_iter()
        .find(|(c, _)| c == &engine)
        .ok_or_else(|| anyhow::anyhow!("Recognizer unavailable"))?;
    if cancelled() {
        return Ok(());
    }
    // SAFETY: all SAPI COM objects belong to this worker. No interface is
    // passed to the UI or retained beyond apartment teardown.
    unsafe {
        let reco: ISpRecognizer =
            CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER)?;
        reco.SetRecognizer(&token)?;
        ensure!(
            token_info(&reco.GetRecognizer()?)? == engine,
            "Unexpected recognizer"
        );
        reco.SetRecoState(SPRST_INACTIVE)?;
        let _purge = Active(reco.clone());
        ensure!(unambiguous(&inputs()?, &mic), "Speech input changed");
        if cancelled() {
            return Ok(());
        }
        let audio: ISpMMSysAudio = CoCreateInstance(&SpMMAudioIn, None, CLSCTX_INPROC_SERVER)?;
        audio.SetDeviceId(mic.ordinal)?;
        let check = || -> Result<()> {
            let mut index = u32::MAX;
            audio.GetDeviceId(&mut index)?;
            ensure!(
                index == mic.ordinal && input(index).as_ref() == Some(&mic),
                "Speech input changed"
            );
            Ok(())
        };
        check()?;
        reco.SetInput(&audio, true)?;
        let ctx = reco.CreateRecoContext()?;
        ctx.SetAudioOptions(SPAO_NONE, null(), null())?;
        // SAPI requires both reserved SPFEI_FLAGCHECK bits.
        let interest = (1u64 << SPEI_RESERVED1.0)
            | (1u64 << SPEI_RESERVED2.0)
            | (1u64 << SPEI_RECOGNITION.0)
            | (1u64 << SPEI_END_SR_STREAM.0);
        ctx.SetNotifyWin32Event()?;
        ctx.SetInterest(interest, interest)?;
        let grammar = ctx.CreateGrammar(1)?;
        grammar.LoadDictation(PCWSTR::null(), SPLO_STATIC)?;
        check()?;
        if cancelled() {
            return Ok(());
        }
        grammar.SetDictationState(SPRS_ACTIVE)?;
        reco.SetRecoState(SPRST_ACTIVE)?;
        mail.listening.store(true, Ordering::Release);
        let started = Instant::now();
        let mut checked = started;
        while !cancelled() && started.elapsed() < Duration::from_secs(4 * 3600) {
            ctx.WaitForNotifyEvent(50)?;
            if checked.elapsed() >= Duration::from_secs(1) {
                check()?;
                checked = Instant::now();
            }
            for _ in 0..16 {
                if cancelled() || !event(&ctx, mail)? {
                    break;
                }
            }
        }
        let _ = grammar.SetDictationState(SPRS_INACTIVE);
        Ok(())
    }
}
