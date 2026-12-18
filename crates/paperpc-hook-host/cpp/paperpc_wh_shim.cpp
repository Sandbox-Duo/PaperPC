// Shim da API Windhawk usada pelo tema nativo Taskbar Styler.
// Implementa as funcoes Wh_* sobre o motor MinHook do PaperPC e liga o
// tema escolhido (lista embutida no proprio source, GPL-3.0) a exportacao
// C usada pela DLL paperpc_hook_host.dll.

#include <windows.h>
#include <commctrl.h>
#include <unordered_map>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cwchar>
#include <string>
#include <vector>
#include <mutex>

#include "windhawk_api.h"

extern "C" {
int MH_Initialize();
int MH_CreateHook(void* target, void* detour, void** original);
int MH_EnableHook(void* target);
int MH_DisableHook(void* target);
int MH_Uninitialize();
}

BOOL Wh_ModInit();
void Wh_ModAfterInit();
void Wh_ModUninit();
void Wh_ModSettingsChanged();

namespace {

std::mutex g_mutex;
std::wstring g_theme;
std::wstring g_logPath;
std::wstring g_storageDir;
std::vector<void*> g_hookTargets;
bool g_initialized = false;
bool g_mhInitialized = false;

std::wstring FormatKey(PCWSTR name, va_list args) {
    if (!name) {
        return L"";
    }
    if (wcschr(name, L'%') == nullptr) {
        return name;
    }
    wchar_t buffer[512];
    _vsnwprintf_s(buffer, _countof(buffer), _TRUNCATE, name, args);
    return buffer;
}

void AppendLog(const wchar_t* text) {
    std::wstring path;
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        path = g_logPath;
    }
    if (path.empty() || !text) {
        return;
    }
    FILE* file = nullptr;
    if (_wfopen_s(&file, path.c_str(), L"a, ccs=UTF-8") == 0 && file) {
        fputws(text, file);
        fputws(L"\n", file);
        fclose(file);
    }
}

}  // namespace

bool DebugLogEnabled() {
    static int enabled = -1;
    if (enabled < 0) {
        enabled = GetEnvironmentVariableW(L"PAPERPC_TASKBAR_DEBUG_LOG", nullptr, 0) > 0 ? 1 : 0;
    }
    return enabled == 1;
}

void PaperPcWhLogVa(PCWSTR format, va_list args) {
    // O Taskbar Styler chama Wh_Log em cada mutacao da arvore visual; escrever
    // para disco por chamada tornava a taskbar lenta. Log detalhado so com
    // PAPERPC_TASKBAR_DEBUG_LOG=1.
    if (!format || !DebugLogEnabled()) {
        return;
    }
    wchar_t buffer[1024];
    _vsnwprintf_s(buffer, _countof(buffer), _TRUNCATE, format, args);
    AppendLog(buffer);
}

int PaperPcWhGetIntSettingVa(PCWSTR name, va_list args) {
    std::wstring key = FormatKey(name, args);
    if (key == L"clickThroughTaskbar") {
        return 0;
    }
    return 0;
}

PCWSTR PaperPcWhGetStringSettingVa(PCWSTR name, va_list args) {
    std::wstring key = FormatKey(name, args);
    std::wstring value;
    if (key == L"theme") {
        std::lock_guard<std::mutex> lock(g_mutex);
        value = g_theme;
    } else if (key == L"clickThroughTaskbar") {
        value = L"0";
    } else if (key == L"xamlDiagnosticsHandling") {
        // "block": evita message boxes no processo Explorer.
        value = L"block";
    } else if (key.rfind(L"styleConstants", 0) == 0 ||
               key.rfind(L"controlStyles", 0) == 0 ||
               key.rfind(L"themeResourceVariables", 0) == 0) {
        value = L"";
    } else {
        value = L"";
    }
    wchar_t* copy = static_cast<wchar_t*>(std::malloc((value.size() + 1) * sizeof(wchar_t)));
    if (!copy) {
        return L"";
    }
    std::wmemcpy(copy, value.c_str(), value.size() + 1);
    return copy;
}

void PaperPcWhFreeStringSetting(PCWSTR value) {
    if (value) {
        std::free(const_cast<wchar_t*>(value));
    }
}

size_t PaperPcWhGetModStoragePath(PWSTR buffer, size_t chars) {
    if (!buffer || chars == 0) {
        return 0;
    }
    std::wstring dir;
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        dir = g_storageDir;
    }
    if (dir.empty()) {
        wchar_t temp[MAX_PATH];
        DWORD length = GetTempPathW(MAX_PATH, temp);
        if (length > 0) {
            dir.assign(temp, length);
            dir += L"paperpc-taskbar";
            CreateDirectoryW(dir.c_str(), nullptr);
        }
    }
    if (dir.size() + 1 > chars) {
        return 0;
    }
    std::wmemcpy(buffer, dir.c_str(), dir.size() + 1);
    return dir.size();
}

size_t PaperPcWhGetBinaryValue(PCWSTR name, void* buffer, size_t size) {
    // Desativa o timer de estatisticas/telemetria do tema original.
    if (name && wcscmp(name, L"statsTimerLastTime") == 0 && buffer && size >= sizeof(ULONGLONG)) {
        ULONGLONG disabled = 0xFFFFFFFFFFFFFFFFULL;
        std::memcpy(buffer, &disabled, sizeof(disabled));
        return sizeof(disabled);
    }
    return 0;
}

BOOL PaperPcWhSetBinaryValue(PCWSTR, const void*, size_t) {
    return TRUE;
}

BOOL PaperPcWhSetFunctionHook(void* target, void* hook, void** original) {
    if (!target || !hook) {
        return FALSE;
    }
    std::lock_guard<std::mutex> lock(g_mutex);
    if (!g_mhInitialized) {
        if (MH_Initialize() == 0) {
            g_mhInitialized = true;
        }
    }
    if (original) {
        *original = nullptr;
    }
    void* trampoline = nullptr;
    if (MH_CreateHook(target, hook, &trampoline) != 0) {
        return FALSE;
    }
    if (original) {
        *original = trampoline;
    }
    if (MH_EnableHook(target) != 0) {
        return FALSE;
    }
    g_hookTargets.push_back(target);
    return TRUE;
}

BOOL PaperPcWhRemoveFunctionHook(void* target) {
    if (!target) {
        return FALSE;
    }
    std::lock_guard<std::mutex> lock(g_mutex);
    MH_DisableHook(target);
    return TRUE;
}

BOOL PaperPcWhApplyHookOperations() {
    return TRUE;
}

const WH_URL_CONTENT* PaperPcWhGetUrlContent(PCWSTR, const WH_URL_CONTENT* const*) {
    return nullptr;
}

void PaperPcWhFreeUrlContent(const WH_URL_CONTENT*) {}

namespace {

struct SubclassEntry {
    PAPERPC_SUBCLASSPROC proc = nullptr;
    UINT_PTR id = 0;
    DWORD_PTR refData = 0;
    WNDPROC original = nullptr;
};

std::mutex g_subclassMutex;
std::unordered_map<HWND, SubclassEntry> g_subclasses;

LRESULT CALLBACK PaperPcSubclassWndProc(HWND hWnd,
                                        UINT uMsg,
                                        WPARAM wParam,
                                        LPARAM lParam) {
    SubclassEntry entry;
    bool found = false;
    {
        std::lock_guard<std::mutex> lock(g_subclassMutex);
        auto it = g_subclasses.find(hWnd);
        if (it != g_subclasses.end()) {
            entry = it->second;
            found = true;
        }
    }
    if (!found) {
        return DefWindowProcW(hWnd, uMsg, wParam, lParam);
    }
    LRESULT result = entry.proc(hWnd, uMsg, wParam, lParam, entry.id, entry.refData);
    if (uMsg == WM_NCDESTROY) {
        std::lock_guard<std::mutex> lock(g_subclassMutex);
        auto it = g_subclasses.find(hWnd);
        if (it != g_subclasses.end()) {
            SetWindowLongPtrW(hWnd, GWLP_WNDPROC,
                              reinterpret_cast<LONG_PTR>(it->second.original));
            g_subclasses.erase(it);
        }
    }
    return result;
}

}  // namespace

BOOL PaperPcSetWindowSubclass(HWND hWnd,
                              PAPERPC_SUBCLASSPROC pfnSubclass,
                              UINT_PTR uIdSubclass,
                              DWORD_PTR dwRefData) {
    if (!hWnd || !pfnSubclass) {
        return FALSE;
    }
    std::lock_guard<std::mutex> lock(g_subclassMutex);
    auto existing = g_subclasses.find(hWnd);
    if (existing != g_subclasses.end()) {
        existing->second.proc = pfnSubclass;
        existing->second.id = uIdSubclass;
        existing->second.refData = dwRefData;
        return TRUE;
    }
    SetLastError(0);
    LONG_PTR previous = SetWindowLongPtrW(
        hWnd, GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(PaperPcSubclassWndProc));
    if (previous == 0 && GetLastError() != 0) {
        return FALSE;
    }
    SubclassEntry entry;
    entry.proc = pfnSubclass;
    entry.id = uIdSubclass;
    entry.refData = dwRefData;
    entry.original = reinterpret_cast<WNDPROC>(previous);
    g_subclasses[hWnd] = entry;
    return TRUE;
}

BOOL PaperPcRemoveWindowSubclass(HWND hWnd, PAPERPC_SUBCLASSPROC, UINT_PTR) {
    if (!hWnd) {
        return FALSE;
    }
    std::lock_guard<std::mutex> lock(g_subclassMutex);
    auto it = g_subclasses.find(hWnd);
    if (it == g_subclasses.end()) {
        return FALSE;
    }
    SetWindowLongPtrW(hWnd, GWLP_WNDPROC,
                      reinterpret_cast<LONG_PTR>(it->second.original));
    g_subclasses.erase(it);
    return TRUE;
}

LRESULT PaperPcDefSubclassProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam) {
    WNDPROC original = nullptr;
    {
        std::lock_guard<std::mutex> lock(g_subclassMutex);
        auto it = g_subclasses.find(hWnd);
        if (it != g_subclasses.end()) {
            original = it->second.original;
        }
    }
    if (original) {
        return CallWindowProcW(original, hWnd, uMsg, wParam, lParam);
    }
    return DefWindowProcW(hWnd, uMsg, wParam, lParam);
}

extern "C" int paperpc_taskbar_init(const wchar_t* theme,
                                    const wchar_t* log_path,
                                    const wchar_t* storage_dir) {
    bool already_initialized = false;
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        already_initialized = g_initialized;
        g_theme = theme ? theme : L"";
        g_logPath = log_path ? log_path : L"";
        g_storageDir = storage_dir ? storage_dir : L"";
    }
    if (already_initialized) {
        // Motor ja carregado no Explorer: troca o tema sem recarregar a DLL.
        Wh_ModSettingsChanged();
        AppendLog(L"PaperPC taskbar styler tema atualizado");
        return 0;
    }
    if (!Wh_ModInit()) {
        AppendLog(L"Wh_ModInit falhou");
        return 1;
    }
    Wh_ModAfterInit();
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        g_initialized = true;
    }
    AppendLog(L"PaperPC taskbar styler inicializado");
    return 0;
}

extern "C" void paperpc_taskbar_update(const wchar_t* theme) {
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        g_theme = theme ? theme : L"";
        if (!g_initialized) {
            return;
        }
    }
    Wh_ModSettingsChanged();
    AppendLog(L"PaperPC taskbar styler atualizado");
}

extern "C" void paperpc_taskbar_shutdown() {
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        if (!g_initialized) {
            return;
        }
    }
    Wh_ModUninit();
    {
        std::lock_guard<std::mutex> lock(g_mutex);
        for (void* target : g_hookTargets) {
            MH_DisableHook(target);
        }
        g_hookTargets.clear();
        if (g_mhInitialized) {
            MH_Uninitialize();
            g_mhInitialized = false;
        }
        g_initialized = false;
    }
    AppendLog(L"PaperPC taskbar styler terminado");
}
