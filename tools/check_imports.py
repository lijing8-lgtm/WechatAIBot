# 解析 PE import table, 逐个验证 DLL + 入口点是否存在
import struct, ctypes, sys

def parse_imports(path):
    """返回 [(dll_name, [function_names...])]"""
    data = open(path, 'rb').read()
    if data[:2] != b'MZ':
        return []
    pe_off = struct.unpack_from('<I', data, 0x3C)[0]
    if data[pe_off:pe_off+4] != b'PE\0\0':
        return []
    machine, num_sec = struct.unpack_from('<HH', data, pe_off+4)
    opt_size = struct.unpack_from('<H', data, pe_off+20)[0]
    opt_off = pe_off + 24
    magic = struct.unpack_from('<H', data, opt_off)[0]
    if magic == 0x20B:  # PE32+
        dd_off = opt_off + 112  # data directories
    else:
        dd_off = opt_off + 96
    import_rva, import_size = struct.unpack_from('<II', data, dd_off + 8*1)  # index 1 = import table
    sec_off = pe_off + 24 + opt_size
    # 找 sections 把 RVA 转 file offset
    sections = []
    for i in range(num_sec):
        s = data[sec_off + i*40 : sec_off + (i+1)*40]
        vsize, vaddr, raw_size, raw_ptr = struct.unpack_from('<IIII', s, 8)
        sections.append((vaddr, vsize, raw_ptr, raw_size))
    def rva_to_off(rva):
        for vaddr, vsize, raw_ptr, raw_size in sections:
            if vaddr <= rva < vaddr + max(vsize, raw_size):
                return raw_ptr + (rva - vaddr)
        return None
    imports = []
    off = rva_to_off(import_rva)
    if off is None:
        return []
    i = 0
    while True:
        entry = data[off + i*20 : off + (i+1)*20]
        if len(entry) < 20: break
        orig_thunk, ts, fwd, name_rva, thunk = struct.unpack_from('<IIIII', entry, 0)
        if orig_thunk == 0 and name_rva == 0: break
        dll_off = rva_to_off(name_rva)
        if dll_off is None: break
        dll_name = data[dll_off:data.find(b'\0', dll_off)].decode('ascii', 'ignore')
        # 遍历 thunk 拿函数名
        funcs = []
        thunk_rva = orig_thunk if orig_thunk else thunk
        t_off = rva_to_off(thunk_rva)
        if t_off is not None:
            j = 0
            while True:
                t = struct.unpack_from('<Q', data, t_off + j*8)[0] if magic == 0x20B else struct.unpack_from('<I', data, t_off + j*4)[0]
                if t == 0: break
                if t & (1 << 31):  # ordinal import
                    funcs.append(f'ORD#{t & 0xFFFF}')
                else:
                    hint_name_rva = t & 0x7FFFFFFF
                    fn_off = rva_to_off(hint_name_rva + 2)
                    if fn_off is not None:
                        fn = data[fn_off:data.find(b'\0', fn_off)].decode('ascii', 'ignore')
                        funcs.append(fn)
                j += 1
        imports.append((dll_name, funcs))
        i += 1
    return imports

path = sys.argv[1]
imports = parse_imports(path)
print(f'=== {path.split(chr(92))[-1]} import check ===')
kernel32 = ctypes.windll.kernel32
bad = []
for dll, funcs in imports:
    h = kernel32.LoadLibraryW(dll)
    if not h:
        bad.append(f'[DLL-MISS] {dll}')
        print(f'[DLL-MISS] {dll}')
        continue
    for fn in funcs:
        if fn.startswith('ORD#'):
            continue
        if not kernel32.GetProcAddress(h, fn.encode()):
            bad.append(f'[ENTRY-MISS] {dll}!{fn}')
            print(f'[ENTRY-MISS] {dll}!{fn}')
    kernel32.FreeLibrary(h)
if not bad:
    print('[OK] all DLLs + entry points exist')
