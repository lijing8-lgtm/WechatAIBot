// ole_dragdrop.rs — 9/10 P0: OLE 拖拽发图/发文件 (老板拍 B 方案)
//   替换旧 set_clipboard_bitmap (CF_BITMAP 偏色/被微信拒) + set_clipboard_files (剪贴板竞争)
//   走 windows 原生 DoDragDrop, 微信 IDropTarget::Drop 接 CF_DIB + CF_HDROP 双格式
//   业界共识 (LAVARONG/wechat-automation-api + 微软官方): 微信 4.0 聊天输入框 mmui::ChatInputField
//   是 native Win32, 完整支持 IDropTarget::Drop 接 CF_DIB + CF_HDROP

use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{IUnknown, IUnknownImpl, IUnknown_Vtbl, Interface, Ref, HRESULT, Error};
use windows::Win32::Foundation::{HWND, HGLOBAL, POINT, RECT, HANDLE, BOOL};
use windows::Win32::System::Com::{
    IDataObject, IDataObject_Vtbl, IEnumFORMATETC, IEnumFORMATETC_Vtbl, FORMATETC, STGMEDIUM,
    TYMED_HGLOBAL, DVASPECT_CONTENT, IAdviseSink,
};
use windows::Win32::System::Ole::{
    DoDragDrop, OleInitialize, OleUninitialize, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

// ============ COM 初始化 ============

static OLE_INIT: Once = Once::new();

pub fn ensure_ole_initialized() {
    OLE_INIT.call_once(|| {
        unsafe {
            if OleInitialize(None).is_err() {
                crate::runtime_log::err("[ole] OleInitialize FAIL");
            }
        }
    });
}

// ============ DIB 数据 ============

pub struct DibBytes {
    pub bytes: Vec<u8>,
}

// ============ DragSource: 手写 vtable (绕开 #[implement] 的 self 引用问题) ============

const CF_HDROP_VAL: u16 = 15;
const CF_DIB_VAL: u16 = 8;

/// COM 对象 (IDataObject)。**首字段必须是 vtable 指针** — `IDataObject::from_raw` 之后
///   所有方法调用都从对象头取 vtable。v5.38.8 (9/10 22:17) 真机崩溃根因: 旧版首字段是
///   `files: Vec<String>`, 它的堆指针被当成 vtable → 调用跳到垃圾地址 → 0xc0000005;
///   而崩点在"左键按下"之后、"松开"之前 → 系统鼠标停在按下态 → 老板看到 ZCode 卡死。
///   这也是"OLE 拖拽从来没有成功过"的真正原因。
#[repr(C)]
pub struct DragSource {
    vtbl: *const IDataObject_Vtbl,
    pub files: Vec<String>,
    pub dib: Option<DibBytes>,
    pub refcount: AtomicU32,
}

impl DragSource {
    pub fn new_files(paths: Vec<String>) -> Self {
        ensure_ole_initialized();
        Self { vtbl: &DS_VTBL, files: paths, dib: None, refcount: AtomicU32::new(1) }
    }
    /// α″ 双格式: 图片同时给 CF_HDROP (文件路径, 微信按"拖文件"处理 = 发原图,
    ///   与老板手动拖图行为 1:1) + CF_DIB (无文件场景兜底)。
    ///   旧版只给 CF_DIB → 微信拖放处理器优先找 CF_HDROP, 找不到才看 DIB, 偏色/拒收风险高。
    pub fn new_image(image_path: &str) -> Result<Self, String> {
        ensure_ole_initialized();
        let bytes = png_or_jpg_to_dib_bytes(image_path)?;
        let files = if std::path::Path::new(image_path).exists() {
            vec![image_path.to_string()]
        } else {
            Vec::new()
        };
        Ok(Self {
            vtbl: &DS_VTBL,
            files,
            dib: Some(DibBytes { bytes }),
            refcount: AtomicU32::new(1),
        })
    }
}

// IUnknown vtable entries
unsafe extern "system" fn ds_query_interface(this: *mut core::ffi::c_void, iid: *const windows::core::GUID, ppv: *mut *mut core::ffi::c_void) -> HRESULT {
    let iid = unsafe { &*iid };
    let known_iids: &[&windows::core::GUID] = &[
        &<IUnknown as Interface>::IID,
        &<IDataObject as Interface>::IID,
    ];
    if known_iids.iter().any(|k| **k == *iid) {
        unsafe { *ppv = this; }
        let p = unsafe { &*(this as *const DragSource) };
        p.refcount.fetch_add(1, Ordering::Relaxed);
        HRESULT(0)
    } else {
        unsafe { *ppv = core::ptr::null_mut(); }
        HRESULT(0x80004002u32 as i32) // E_NOINTERFACE
    }
}

unsafe extern "system" fn ds_add_ref(this: *mut core::ffi::c_void) -> u32 {
    let p = unsafe { &*(this as *const DragSource) };
    p.refcount.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn ds_release(this: *mut core::ffi::c_void) -> u32 {
    let p = unsafe { &*(this as *const DragSource) };
    let prev = p.refcount.fetch_sub(1, Ordering::Relaxed);
    if prev == 1 {
        // 最后一次 release: 释放 self
        unsafe { drop(Box::from_raw(this as *mut DragSource)); }
    }
    prev - 1
}

// IDataObject::GetData
unsafe extern "system" fn ds_get_data(this: *mut core::ffi::c_void, pformatetcin: *const FORMATETC, pmedium: *mut STGMEDIUM) -> HRESULT {
    let ds = unsafe { &*(this as *const DragSource) };
    let fmt = unsafe { &*pformatetcin };
    if fmt.tymed as u32 != TYMED_HGLOBAL.0 as u32 {
        return HRESULT(1); // E_FAIL
    }
    // α″ 格式修正: CF_DIB 规范 = BITMAPINFOHEADER + 像素, **不含 14 字节 "BM" 文件头**。
    //   旧版把整个 .bmp 文件塞进 CF_DIB → 微信按 DIB 解析首字段 (bfType 两字节污染
    //   BITMAPINFOHEADER.biSize) → 解码失败/拒收 (v5.38.7 发图不成交的第二处暗伤)。
    //   DibBytes.bytes 仍存完整 BMP (单测/调试友好), 仅在此供给路径剥头。
    let bytes_result: Result<Vec<u8>, HRESULT> = if fmt.cfFormat == CF_DIB_VAL {
        match &ds.dib {
            Some(d) => {
                if d.bytes.len() > 14 && &d.bytes[0..2] == b"BM" {
                    Ok(d.bytes[14..].to_vec())
                } else {
                    Ok(d.bytes.clone())
                }
            }
            None => return HRESULT(1),
        }
    } else if fmt.cfFormat == CF_HDROP_VAL {
        if ds.files.is_empty() { return HRESULT(1); }
        match build_dropfiles(&ds.files) {
            Ok(b) => Ok(b),
            Err(_) => return HRESULT(1),
        }
    } else {
        return HRESULT(1);
    };
    let bytes = match bytes_result {
        Ok(b) => b,
        Err(h) => return h,
    };
    let h = match unsafe { alloc_hglobal_from_slice(&bytes) } {
        Ok(h) => h,
        Err(_) => return HRESULT(1),
    };
    unsafe {
        (*pmedium).tymed = TYMED_HGLOBAL.0 as u32;
        // STGMEDIUM_0 is a union; transmute hGlobal into it
        (*pmedium).u = std::mem::transmute::<HGLOBAL, _>(h);
        (*pmedium).pUnkForRelease = std::mem::ManuallyDrop::new(None);
    }
    HRESULT(0)
}

unsafe extern "system" fn ds_get_data_here(_this: *mut core::ffi::c_void, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> HRESULT { HRESULT(0x80004001u32 as i32) }
unsafe extern "system" fn ds_query_get_data(this: *mut core::ffi::c_void, pformatetc: *const FORMATETC) -> HRESULT {
    let ds = unsafe { &*(this as *const DragSource) };
    let fmt = unsafe { &*pformatetc };
    if fmt.tymed as u32 != TYMED_HGLOBAL.0 as u32 { return HRESULT(1); }
    if fmt.cfFormat == CF_DIB_VAL && ds.dib.is_some() { HRESULT(0) }
    else if fmt.cfFormat == CF_HDROP_VAL && !ds.files.is_empty() { HRESULT(0) }
    else { HRESULT(1) }
}
unsafe extern "system" fn ds_get_canonical(_this: *mut core::ffi::c_void, _pformatectin: *const FORMATETC, pformatetcout: *mut FORMATETC) -> HRESULT {
    unsafe { *pformatetcout = FORMATETC::default(); }
    HRESULT(0x80004001u32 as i32)
}
unsafe extern "system" fn ds_set_data(_this: *mut core::ffi::c_void, _pformatetc: *const FORMATETC, _pmedium: *const STGMEDIUM, _frelease: BOOL) -> HRESULT { HRESULT(0x80004001u32 as i32) }

// IEnumFORMATETC: 列 2 种格式
unsafe extern "system" fn ds_enum_format_etc(this: *mut core::ffi::c_void, dwdirection: u32, ppenumformatetc: *mut *mut core::ffi::c_void) -> HRESULT {
    if dwdirection != 0 { unsafe { *ppenumformatetc = core::ptr::null_mut(); } return HRESULT(1); }
    let ds = unsafe { &*(this as *const DragSource) };
    let mut formats: Vec<FORMATETC> = Vec::new();
    if ds.dib.is_some() { formats.push(make_formatetc(CF_DIB_VAL)); }
    if !ds.files.is_empty() { formats.push(make_formatetc(CF_HDROP_VAL)); }
    if formats.is_empty() {
        unsafe { *ppenumformatetc = core::ptr::null_mut(); }
        return HRESULT(1);
    }
    let efe = EnumFormatEtc {
        vtbl: &EFE_VTBL,
        formats,
        index: AtomicU32::new(0),
        refcount: AtomicU32::new(1),
    };
    let raw = Box::into_raw(Box::new(efe)) as *mut core::ffi::c_void;
    unsafe { *ppenumformatetc = raw; }
    HRESULT(0)
}

unsafe extern "system" fn ds_d_advise(_this: *mut core::ffi::c_void, _pformatetc: *const FORMATETC, _advf: u32, _padvsink: *mut core::ffi::c_void, _pdwconnection: *mut u32) -> HRESULT { HRESULT(0x80004001u32 as i32) }
unsafe extern "system" fn ds_d_unadvise(_this: *mut core::ffi::c_void, _dwconnection: u32) -> HRESULT { HRESULT(0x80004001u32 as i32) }
unsafe extern "system" fn ds_enum_d_advise(_this: *mut core::ffi::c_void, _ppenumadvise: *mut *mut core::ffi::c_void) -> HRESULT {
    unsafe { *_ppenumadvise = core::ptr::null_mut(); }
    HRESULT(0x80004001u32 as i32)
}

static DS_VTBL: IDataObject_Vtbl = IDataObject_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: ds_query_interface,
        AddRef: ds_add_ref,
        Release: ds_release,
    },
    GetData: ds_get_data,
    GetDataHere: ds_get_data_here,
    QueryGetData: ds_query_get_data,
    GetCanonicalFormatEtc: ds_get_canonical,
    SetData: ds_set_data,
    EnumFormatEtc: ds_enum_format_etc,
    DAdvise: ds_d_advise,
    DUnadvise: ds_d_unadvise,
    EnumDAdvise: ds_enum_d_advise,
};

impl DragSource {
    /// 把 self 包成 IDataObject (Box<DragSource> 内存前 4 字节为 vtable 指针, 但 windows crate 的 IDataObject 期望标准 COM vtable)
    /// 实际上 IDataObject 是 *mut *mut vtable, 我们传 raw pointer 即可
    pub fn into_idataobject(self: Box<Self>) -> IDataObject {
        let raw = Box::into_raw(self) as *mut core::ffi::c_void;
        unsafe { IDataObject::from_raw(raw) }
    }
}

// ============ EnumFormatEtc: IEnumFORMATETC ============

/// IEnumFORMATETC 对象。同样**首字段必须是 vtable 指针** (v5.38.8 崩溃根因的第二处:
///   旧版首字段是 `formats: Vec<FORMATETC>`, 且 AddRef/Release 复用了 DragSource 的实现
///   → 对枚举对象做 IUnknown 操作会按 DragSource 的偏移读写, 甚至用错误尺寸 Box::from_raw 释放)。
#[repr(C)]
struct EnumFormatEtc {
    vtbl: *const IEnumFORMATETC_Vtbl,
    formats: Vec<FORMATETC>,
    index: AtomicU32,
    refcount: AtomicU32,
}

unsafe extern "system" fn efe_add_ref(this: *mut core::ffi::c_void) -> u32 {
    let p = unsafe { &*(this as *const EnumFormatEtc) };
    p.refcount.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn efe_release(this: *mut core::ffi::c_void) -> u32 {
    let p = unsafe { &*(this as *const EnumFormatEtc) };
    let prev = p.refcount.fetch_sub(1, Ordering::Relaxed);
    if prev == 1 {
        unsafe { drop(Box::from_raw(this as *mut EnumFormatEtc)); }
    }
    prev - 1
}

unsafe extern "system" fn efe_query_interface(this: *mut core::ffi::c_void, iid: *const windows::core::GUID, ppv: *mut *mut core::ffi::c_void) -> HRESULT {
    let iid = unsafe { &*iid };
    if *iid == <IUnknown as Interface>::IID || *iid == <IEnumFORMATETC as Interface>::IID {
        unsafe { *ppv = this; }
        efe_add_ref(this);
        HRESULT(0)
    } else {
        unsafe { *ppv = core::ptr::null_mut(); }
        HRESULT(0x80004002u32 as i32)
    }
}

unsafe extern "system" fn efe_next(this: *mut core::ffi::c_void, cfetch: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
    let efe = unsafe { &*(this as *const EnumFormatEtc) };
    let mut fetched = 0u32;
    let start = efe.index.load(Ordering::Relaxed);
    for i in 0..cfetch {
        let idx = start + i;
        if (idx as usize) >= efe.formats.len() { break; }
        unsafe { *rgelt.add(i as usize) = efe.formats[idx as usize].clone(); }
        fetched += 1;
    }
    efe.index.store(start + fetched, Ordering::Relaxed);
    if !pceltfetched.is_null() { unsafe { *pceltfetched = fetched; } }
    if fetched == cfetch { HRESULT(0) } else { HRESULT(1) }
}
unsafe extern "system" fn efe_skip(this: *mut core::ffi::c_void, celt: u32) -> HRESULT {
    let efe = unsafe { &*(this as *const EnumFormatEtc) };
    let cur = efe.index.load(Ordering::Relaxed);
    efe.index.store(cur + celt, Ordering::Relaxed);
    HRESULT(0)
}
unsafe extern "system" fn efe_reset(this: *mut core::ffi::c_void) -> HRESULT {
    let efe = unsafe { &*(this as *const EnumFormatEtc) };
    efe.index.store(0, Ordering::Relaxed);
    HRESULT(0)
}
unsafe extern "system" fn efe_clone(_this: *mut core::ffi::c_void, _ppenum: *mut *mut core::ffi::c_void) -> HRESULT {
    unsafe { *_ppenum = core::ptr::null_mut(); }
    HRESULT(1)
}

static EFE_VTBL: IEnumFORMATETC_Vtbl = IEnumFORMATETC_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: efe_query_interface,
        AddRef: efe_add_ref,
        Release: efe_release,
    },
    Next: efe_next,
    Skip: efe_skip,
    Reset: efe_reset,
    Clone: efe_clone,
};

// ============ 辅助函数 ============

fn make_formatetc(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe fn alloc_hglobal_from_slice(bytes: &[u8]) -> Result<HGLOBAL, String> {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
        .map_err(|e| format!("GlobalAlloc: {}", e))?;
    if hmem.is_invalid() { return Err("GlobalAlloc invalid".into()); }
    let ptr = GlobalLock(hmem);
    if ptr.is_null() { return Err("GlobalLock null".into()); }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
    let _ = GlobalUnlock(hmem);
    Ok(hmem)
}

/// α″ 探针 V 供料: 标准 CF_DIB 剪贴板载荷 = BITMAPINFOHEADER + 像素 (剥 "BM" 文件头)。
///   CF_DIB 规范不含 BMP 文件头, 带头上层解析必错位 (v5.38.7 暗伤同源修正)。
pub fn dib_clipboard_bytes(path: &str) -> Result<Vec<u8>, String> {
    let full = png_or_jpg_to_dib_bytes(path)?;
    if full.len() > 14 && &full[0..2] == b"BM" {
        Ok(full[14..].to_vec())
    } else {
        Ok(full)
    }
}

fn png_or_jpg_to_dib_bytes(path: &str) -> Result<Vec<u8>, String> {
    use image::ImageReader;
    let img = ImageReader::open(path)
        .map_err(|e| format!("ImageReader::open: {}", e))?
        .with_guessed_format()
        .map_err(|e| format!("with_guessed_format: {}", e))?
        .decode()
        .map_err(|e| format!("decode: {}", e))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as i32, rgba.height() as i32);
    if w <= 0 || h <= 0 { return Err(format!("invalid dims {}x{}", w, h)); }
    let mut bgra: Vec<u8> = Vec::with_capacity((w * h * 4) as usize);
    for chunk in rgba.chunks_exact(4) {
        bgra.push(chunk[2]); bgra.push(chunk[1]); bgra.push(chunk[0]); bgra.push(chunk[3]);
    }
    let pixel_bytes = (w * h * 4) as usize;
    let mut bmi = BITMAPINFOHEADER::default();
    bmi.biSize = 40; bmi.biWidth = w; bmi.biHeight = -h; bmi.biPlanes = 1;
    bmi.biBitCount = 32; bmi.biCompression = 0; bmi.biSizeImage = pixel_bytes as u32;
    let bmi_bytes = unsafe {
        std::slice::from_raw_parts(&bmi as *const _ as *const u8, std::mem::size_of::<BITMAPINFOHEADER>())
    };
    let file_size = (14 + 40 + pixel_bytes) as u32;
    let pixel_offset = 14u32 + 40;
    let mut bfh = Vec::with_capacity(14);
    bfh.extend_from_slice(b"BM");
    bfh.extend_from_slice(&file_size.to_le_bytes());
    bfh.extend_from_slice(&[0u8, 0]);
    bfh.extend_from_slice(&[0u8, 0]);
    bfh.extend_from_slice(&pixel_offset.to_le_bytes());
    let mut out = Vec::with_capacity(14 + 40 + pixel_bytes);
    out.extend_from_slice(&bfh);
    out.extend_from_slice(bmi_bytes);
    out.extend_from_slice(&bgra);
    Ok(out)
}

fn build_dropfiles(paths: &[String]) -> Result<Vec<u8>, String> {
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(&20u32.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    for p in paths {
        let w: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
        for c in &w { buf.extend_from_slice(&c.to_le_bytes()); }
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    Ok(buf)
}

// ============ 公开 API: DoDragDrop ============

/// ⚠ 已废弃 (α″ 支柱③ 根因#3): 裸调 DoDragDrop 没有真实鼠标按下/移动/释放,
///   OLE 状态机在"按钮未按下 + 位移未过 SM_CXDRAG 阈值"时立即返回 DRAGDROP_S_CANCEL
///   (0x00040191) — 这就是 v5.38.7 之前"OLE 拖拽从来没成功过"的全部原因。
///   生产路径请改用 [`drag_drop_with_gesture`]。保留本函数仅作对照组 (live 探针两版对比)。
#[deprecated(note = "裸调必被取消; 用 drag_drop_with_gesture (完整鼠标手势版)")]
pub fn drag_drop_to_wechat(target_hwnd: HWND, data: &IDataObject) -> Result<(), String> {
    ensure_ole_initialized();
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(target_hwnd, &mut rect).is_err() {
            return Err("GetClientRect FAIL".into());
        }
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) * 3 / 4;
        let mut effect = DROPEFFECT_NONE;
        let hr = DoDragDrop(data, None, DROPEFFECT_COPY, &mut effect);
        crate::runtime_log::info(&format!(
            "[ole] (bare, deprecated) DoDragDrop end hr=0x{:08x} effect=0x{:x}", hr.0, effect.0
        ));
        if hr.is_ok() || hr.0 == 0x00040190 { Ok(()) }
        else if hr.0 == 0x00040191 { Err("拖拽被取消 (裸调必然: 无鼠标手势)".into()) }
        else { Err(format!("DoDragDrop FAIL hr=0x{:08x}", hr.0)) }
    }
}

/// α″ 支柱③ 探针 O: **完整鼠标手势**的 OLE 拖拽 (修复根因#3)。
///
/// 时序 (经典程序化拖拽配方):
///   1) 光标移到微信聊天区上方起点 → mouse_event LEFTDOWN (真实左键按下)
///   2) 隔离线程 STA COM 里调 DoDragDrop (阻塞模态循环, 自己跟踪光标下目标)
///   3) 控制线程: 先横移 (阈值+15px) 越过 SM_CXDRAG 激活拖拽, 再分步下移到落点
///      (输入框中心, 与 watcher 同款 right-100/bottom-100 规则) → 停顿 → LEFTUP
///   4) DoDragDrop 返回 effect; 只有 DROPEFFECT_COPY 才算微信 IDropTarget::Drop 接单
///
/// 安全性: 全程零键盘、零剪贴板锁; 抢焦点/鼠标在老板 9/10 拍板允许范围内。
pub fn drag_drop_with_gesture(target_hwnd: HWND, data: &IDataObject) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        mouse_event, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindowRect, SetCursorPos, SM_CXDRAG, SM_CYDRAG,
    };

    // 1) 几何: 起点 = 聊天区上部, 落点 = 输入框中心 (屏幕坐标)
    let (start, drop_pt, thresh) = unsafe {
        let mut wr = RECT::default();
        GetWindowRect(target_hwnd, &mut wr).map_err(|_| "GetWindowRect FAIL".to_string())?;
        if wr.right - wr.left < 200 || wr.bottom - wr.top < 200 {
            return Err(format!("微信窗口几何异常: {:?}", (wr.right - wr.left, wr.bottom - wr.top)));
        }
        let drop = POINT { x: wr.right - 100, y: wr.bottom - 100 };
        let thresh = GetSystemMetrics(SM_CXDRAG).max(GetSystemMetrics(SM_CYDRAG)).max(4) + 15;
        let start = POINT { x: drop.x, y: (wr.top + 120).max(drop.y - 300) };
        (start, drop, thresh)
    };
    crate::runtime_log::info(&format!(
        "[ole] gesture start=({},{}) drop=({},{}) thresh={}",
        start.x, start.y, drop_pt.x, drop_pt.y, thresh
    ));

    // 2) 先把拖拽线程和 COM 引用备好 —— **必须在按下左键之前**。
    //    v5.38.8 (9/10 真机): 旧版先 LEFTDOWN 再 AddRef/建线程, 一旦这段里出任何问题,
    //    左键已经按下却没人松 → 系统鼠标停在按下态 (用户看到别的软件"卡死")。
    //    现改为握手式: 线程先起来等信号; 主线程按下左键后才放行 DoDragDrop。
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (tx, rx) = std::sync::mpsc::channel::<(i32, i32)>(); // (hr.0, effect.0)
    // COM 指针非 Send: 以裸指针 isize 过线程边界, 先 AddRef 一份引用,
    // 线程内 IDataObject::from_raw 接管并在 drop 时 Release (引用计数守恒)
    let data_ptr = SendIface(unsafe {
        // windows-core 0.58 未暴露 AddRef 方法 → 直接走 IUnknown vtable
        (<IDataObject as Interface>::vtable(data).base__.AddRef)(<IDataObject as Interface>::as_raw(data))
            as isize
    });
    struct SendIface(isize);
    unsafe impl Send for SendIface {}
    let drag_thread = std::thread::Builder::new()
        .name("ole-drag".into())
        .spawn(move || {
            let data2: IDataObject = unsafe { IDataObject::from_raw(data_ptr.0 as *mut _) };
            // STA: DoDragDrop 要求 OLE 初始化; 本线程自行 CoInitializeEx
            let hr_init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let owned_com = hr_init.is_ok();
            // 等主线程"左键已按下"的信号; 主线程放弃 (断开通道) → 不进场直接退出
            if go_rx.recv().is_err() {
                if owned_com {
                    unsafe { CoUninitialize() };
                }
                let _ = tx.send((0x80004004u32 as i32, 0)); // E_ABORT
                return;
            }
            let mut effect = DROPEFFECT_NONE;
            let hr = unsafe { DoDragDrop(&data2, None, DROPEFFECT_COPY, &mut effect) };
            if owned_com {
                unsafe { CoUninitialize() };
            }
            let _ = tx.send((hr.0, effect.0 as i32));
        });
    let _drag_thread = match drag_thread {
        Ok(t) => t,
        // 线程都没起来 → 左键还没按下, 直接失败即可 (无需松键)
        Err(_) => return Err("拖拽线程创建失败".into()),
    };

    // 3) 真实左键按下 (DoDragDrop 状态机入场券) → 立刻放行拖拽线程
    unsafe {
        if SetCursorPos(start.x, start.y).is_err() {
            drop(go_tx); // 断开握手 → 线程不进场, 自行收尾
            return Err(format!("SetCursorPos 起点失败 ({},{})", start.x, start.y));
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(60));
    unsafe { mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0) };
    let _ = go_tx.send(());
    std::thread::sleep(std::time::Duration::from_millis(40));

    let gesture = (|| -> Result<(), String> {
        std::thread::sleep(std::time::Duration::from_millis(80)); // 等 DoDragDrop 进模态循环
        // 3a) 越过拖拽阈值 → OLE 进入拖拽态 (向光标下窗口发 DragEnter)
        if unsafe { SetCursorPos(start.x + thresh, start.y) }.is_err() {
            return Err("阈值移动 SetCursorPos 失败".into());
        }
        // 3b) 分 8 步移到落点 (让 DragOver 逐窗跟踪, 每步 30ms)
        for i in 1..=8 {
            let t = i as f64 / 8.0;
            let x = start.x + thresh + ((drop_pt.x - start.x - thresh) as f64 * t).round() as i32;
            let y = (start.y as f64 + (drop_pt.y - start.y) as f64 * t).round() as i32;
            if unsafe { SetCursorPos(x, y) }.is_err() {
                return Err(format!("中途 SetCursorPos 失败 ({},{})", x, y));
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        Ok(())
    })();

    // 4) 无论移动是否全成功, 必须释放左键, 否则系统卡在按下态
    std::thread::sleep(std::time::Duration::from_millis(150)); // 落点停顿, GiveFeedback/Drop 落地
    unsafe { mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0) };
    if let Err(e) = gesture {
        // 不 join (左键已松开): 拖拽线程若仍停在 DoDragDrop 里, 让它自己收尾 —
        //   阻塞等待会把本轮 handler 拖死 (老板红线: 宁可这一轮失败, 不能卡住)
        return Err(e);
    }

    // 5) 等结果 (拖拽循环应在 LEFTUP 后立即返回; 2s 保护)
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5000);
    let (hr0, effect0) = loop {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(v) => break v,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err("拖拽线程异常退出".into())
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if std::time::Instant::now() >= deadline {
                    crate::runtime_log::warn(
                        "[ole] DoDragDrop 在 LEFTUP 后 5s 仍未返回 — 放弃等待 (左键已松开, 不阻塞本轮)",
                    );
                    return Err("DoDragDrop 未在 LEFTUP 后 5s 内返回 (疑似微信未接拖拽)".into());
                }
            }
        }
    };
    crate::runtime_log::info(&format!(
        "[ole] gesture end hr=0x{:08x} effect=0x{:x} (COPY=0x1)", hr0, effect0
    ));
    // S_OK(0) 且 effect==DROPEFFECT_COPY → Drop 被接受
    if hr0 == 0 && effect0 == DROPEFFECT_COPY.0 as i32 {
        Ok(())
    } else if hr0 == 0x00040191 {
        Err("微信取消了拖拽 (DragLeave: 落点不接受此数据)".into())
    } else {
        Err(format!("拖拽未成交 hr=0x{:08x} effect=0x{:x}", hr0, effect0))
    }
}

// ============ 单元测试 ============

#[cfg(test)]
mod tests {
    use super::*;

    /// v5.38.8 (9/10 真机 0xc0000005 崩溃) 回归闸: COM 对象首字段必须是 vtable 指针。
    ///   旧版首字段是 Vec, `IDataObject::from_raw` 后把 Vec 的堆指针当 vtable 调用 → 跳垃圾地址。
    #[test]
    fn test_com_object_vtable_is_first_field() {
        let ds = Box::new(DragSource::new_files(vec!["C:\\x.txt".to_string()]));
        let first = unsafe { *(ds.as_ref() as *const DragSource as *const *const IDataObject_Vtbl) };
        assert_eq!(
            first,
            &DS_VTBL as *const IDataObject_Vtbl,
            "DragSource 首字段必须是 IDataObject vtable 指针 (否则 IDataObject 调用会跳垃圾地址)"
        );
        let efe = Box::new(EnumFormatEtc {
            vtbl: &EFE_VTBL,
            formats: vec![make_formatetc(CF_DIB_VAL)],
            index: AtomicU32::new(0),
            refcount: AtomicU32::new(1),
        });
        let efe_first = unsafe { *(efe.as_ref() as *const EnumFormatEtc as *const *const IEnumFORMATETC_Vtbl) };
        assert_eq!(efe_first, &EFE_VTBL as *const IEnumFORMATETC_Vtbl);
    }

    /// 通过 IUnknown vtable 真调一次 AddRef/Release: 布局错了这里就会 0xc0000005 (崩测试进程),
    ///   布局对了则引用计数一加一减, 且不释放对象。
    #[test]
    fn test_idataobject_vtable_dispatch_addref_release() {
        let obj = Box::new(DragSource::new_files(vec!["C:\\x.txt".to_string()])).into_idataobject();
        unsafe {
            let vt = <IDataObject as Interface>::vtable(&obj);
            let raw = <IDataObject as Interface>::as_raw(&obj);
            let before = (vt.base__.AddRef)(raw);
            let after = (vt.base__.Release)(raw);
            assert_eq!(after, before - 1, "AddRef/Release 必须成对且计数守恒");
        }
        // obj 在这里 drop → 最后一次 Release → 释放堆内存 (不泄漏/不重复释放)
    }

    #[test]
    fn test_build_dropfiles_single() {
        let paths = vec!["D:\\test\\file.txt".to_string()];
        let buf = build_dropfiles(&paths).unwrap();
        let p_files = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        assert_eq!(p_files, 20);
        let f_w = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
        assert_eq!(f_w, 1);
    }

    #[test]
    fn test_png_to_dib_bytes_minimal() {
        use image::{ImageBuffer, Rgba};
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(2, 2, |_x, _y| Rgba([255u8, 0, 0, 255]));
        let tmp = std::env::temp_dir().join("ole_dragdrop_test.png");
        img.save(&tmp).unwrap();
        let bytes = png_or_jpg_to_dib_bytes(tmp.to_str().unwrap()).unwrap();
        assert_eq!(bytes.len(), 14 + 40 + 16);
        assert_eq!(&bytes[0..2], b"BM");
        let _ = std::fs::remove_file(tmp);
    }

    /// v5.38.8 (剪贴板路成为生产默认通道): 校验**真正送进剪贴板**的那份字节是否符合 CF_DIB 规范。
    ///   CF_DIB = BITMAPINFOHEADER + 像素, **不含** 14 字节 "BM" 文件头 (v5.38.3 就是栽在格式上)。
    ///   这条不过 → 微信粘不出图片, 老板看到的还是"发图失败"。
    #[test]
    fn test_clipboard_dib_is_spec_conformant() {
        use image::{ImageBuffer, Rgba};
        // 3x2: 非正方形 + 宽度非 4 的倍数 (顺带看有没有被错误地按行对齐)
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_fn(3, 2, |x, y| Rgba([(x * 40) as u8, (y * 80) as u8, 200, 255]));
        let tmp = std::env::temp_dir().join("wk_cf_dib_test.png");
        img.save(&tmp).unwrap();
        let bytes = dib_clipboard_bytes(tmp.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(tmp);

        assert_ne!(&bytes[0..2], b"BM", "CF_DIB 不得带 14 字节 BM 文件头");
        let u32at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let i32at = |o: usize| i32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        assert_eq!(u32at(0), 40, "biSize 必须是 40");
        assert_eq!(i32at(4), 3, "biWidth");
        assert_eq!(i32at(8), -2, "biHeight 必须为负 (自上而下 DIB)");
        assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), 1, "biPlanes 必须是 1");
        assert_eq!(u16::from_le_bytes([bytes[14], bytes[15]]), 32, "biBitCount 必须是 32");
        assert_eq!(u32at(16), 0, "biCompression 必须是 BI_RGB(0)");
        assert_eq!(bytes.len(), 40 + 3 * 2 * 4, "像素字节数 = w*h*4");
        assert_eq!(&bytes[40..44], &[200, 0, 0, 255], "首像素必须按 BGRA 排布");
    }
}

// ============ test_api: 暴露给集成测试 (tests/ole_dragdrop_e2e.rs) ============
//   模拟 IDropTarget 接收 DragSource GetData 的字节流, 验证格式正确性
pub mod test_api {
    use super::*;
    use windows::Win32::System::Com::{IDataObject, STGMEDIUM};

    pub fn drag_source_new_files(paths: Vec<String>) -> Box<DragSource> {
        Box::new(DragSource::new_files(paths))
    }
    pub fn drag_source_new_image(path: &str) -> Result<Box<DragSource>, String> {
        DragSource::new_image(path).map(Box::new)
    }
    pub fn drag_source_new_dual(image_path: &str, files: Vec<String>) -> Result<Box<DragSource>, String> {
        let bytes = png_or_jpg_to_dib_bytes(image_path)?;
        Ok(Box::new(DragSource {
            vtbl: &DS_VTBL,
            files,
            dib: Some(DibBytes { bytes }),
            refcount: AtomicU32::new(1),
        }))
    }
    pub fn drag_source_into_idataobject(ds: Box<DragSource>) -> IDataObject {
        ds.into_idataobject()
    }

    /// 模拟 IDropTarget::GetData: 给 cf + tymed, 返回 STGMEDIUM
    ///   调用 vtable 的 GetData entry point (需要把 IDataObject raw ptr 还原)
    pub fn call_get_data(data: &IDataObject, cf: u16, tymed: u32) -> Option<STGMEDIUM> {
        let mut fmt = FORMATETC::default();
        fmt.cfFormat = cf;
        fmt.tymed = tymed;
        fmt.dwAspect = DVASPECT_CONTENT.0;
        fmt.lindex = -1;
        fmt.ptd = std::ptr::null_mut();
        let mut stg = STGMEDIUM::default();
        unsafe {
            // 直接调 vtable entry, 用 windows_core 提供的 QueryGetData + GetData 路径
            // 这里用 unsafe 强转 IDataObject 指针, 再调用 vtable.GetData
            let hr = data.GetData(&fmt);
            if hr.is_err() { return None; }
            // GetData 返 STGMEDIUM by value, windows crate 把它包成 HRESULT + out param
            // 实际签名: fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM>
            let res = data.GetData(&fmt);
            match res {
                Ok(s) => { stg = s; Some(stg) }
                Err(_) => None,
            }
        }
    }

    pub fn call_query_get_data(data: &IDataObject, cf: u16, tymed: u32) -> i32 {
        let mut fmt = FORMATETC::default();
        fmt.cfFormat = cf;
        fmt.tymed = tymed;
        fmt.dwAspect = DVASPECT_CONTENT.0;
        fmt.lindex = -1;
        fmt.ptd = std::ptr::null_mut();
        unsafe { data.QueryGetData(&fmt).0 }
    }

    pub fn call_enum_format_etc(data: &IDataObject) -> Vec<FORMATETC> {
        unsafe {
            let en = data.EnumFormatEtc(0).expect("EnumFormatEtc DATADIR_GET 应成功");
            let mut out = Vec::new();
            loop {
                let mut buf = [FORMATETC::default(); 8];
                let mut fetched: u32 = 0;
                let hr = en.Next(&mut buf, Some(&mut fetched));
                for i in 0..fetched as usize {
                    out.push(buf[i].clone());
                }
                if hr.0 != 0 || fetched < buf.len() as u32 { break; }
            }
            out
        }
    }

    /// 从 STGMEDIUM 提取 hGlobal 的字节内容 (复制到 Vec<u8>)
    pub unsafe fn extract_hglobal_bytes(stg: &STGMEDIUM) -> Vec<u8> {
        use windows::Win32::System::Memory::GlobalSize;
        // STGMEDIUM_0 是 union { hGlobal, hBitmap, ... }, union 第一个字段是 hGlobal: HGLOBAL
        // 但 windows crate 用 ManuallyDrop + Option<IUnknown> 包了第二字段, 内存布局稳定
        // 安全做法: 复制整个 union 到栈上, 拿首字段 hGlobal
        let u_copy: windows::Win32::System::Com::STGMEDIUM_0 = std::ptr::read(&stg.u);
        let h: HGLOBAL = std::mem::transmute_copy(&u_copy);
        if h.is_invalid() { return Vec::new(); }
        let ptr = GlobalLock(h);
        if ptr.is_null() { return Vec::new(); }
        let size = GlobalSize(h);
        let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
        let _ = GlobalUnlock(h);
        bytes
    }
}