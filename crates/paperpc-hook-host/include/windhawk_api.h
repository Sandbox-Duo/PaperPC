#pragma once
#include <windows.h>
#include <cstdarg>
#include <cstddef>

#ifndef WH_MOD_ID
#define WH_MOD_ID L"paperpc-taskbar-styler"
#endif
#ifndef WH_MOD_VERSION
#define WH_MOD_VERSION L"1.11.2"
#endif

typedef struct tagWH_URL_CONTENT {
    const char* data;
    size_t length;
    int statusCode;
} WH_URL_CONTENT;

typedef struct tagWH_GET_URL_CONTENT_OPTIONS {
    size_t optionsSize;
    PCWSTR targetFilePath;
} WH_GET_URL_CONTENT_OPTIONS;

typedef struct tagWH_SYMBOL_HOOK {
    const struct { PCWSTR string; size_t length; }* symbols;
    size_t symbolsCount;
    void** pOriginalFunction;
    void* hookFunction;
    bool optional;
} WH_SYMBOL_HOOK;

typedef struct tagWH_HOOK_SYMBOLS_OPTIONS {
    size_t optionsSize;
    PCWSTR symbolServer;
    BOOL noUndecoratedSymbols;
    PCWSTR onlineCacheUrl;
} WH_HOOK_SYMBOLS_OPTIONS;

void PaperPcWhLogVa(PCWSTR format, va_list args);
int PaperPcWhGetIntSettingVa(PCWSTR name, va_list args);
PCWSTR PaperPcWhGetStringSettingVa(PCWSTR name, va_list args);
void PaperPcWhFreeStringSetting(PCWSTR value);
size_t PaperPcWhGetModStoragePath(PWSTR buffer, size_t chars);
size_t PaperPcWhGetBinaryValue(PCWSTR name, void* buffer, size_t size);
BOOL PaperPcWhSetBinaryValue(PCWSTR name, const void* buffer, size_t size);
BOOL PaperPcWhSetFunctionHook(void* target, void* hook, void** original);
BOOL PaperPcWhRemoveFunctionHook(void* target);
BOOL PaperPcWhApplyHookOperations();
const WH_URL_CONTENT* PaperPcWhGetUrlContent(PCWSTR url, const WH_URL_CONTENT* const* options);
void PaperPcWhFreeUrlContent(const WH_URL_CONTENT* content);

inline void Wh_Log(PCWSTR format, ...) {
    va_list args;
    va_start(args, format);
    PaperPcWhLogVa(format, args);
    va_end(args);
}
inline int Wh_GetIntSetting(PCWSTR name, ...) {
    va_list args;
    va_start(args, name);
    int result = PaperPcWhGetIntSettingVa(name, args);
    va_end(args);
    return result;
}
inline PCWSTR Wh_GetStringSetting(PCWSTR name, ...) {
    va_list args;
    va_start(args, name);
    PCWSTR result = PaperPcWhGetStringSettingVa(name, args);
    va_end(args);
    return result;
}
inline void Wh_FreeStringSetting(PCWSTR value) { PaperPcWhFreeStringSetting(value); }
inline size_t Wh_GetModStoragePath(PWSTR buffer, size_t chars) { return PaperPcWhGetModStoragePath(buffer, chars); }
inline size_t Wh_GetBinaryValue(PCWSTR name, void* buffer, size_t size) { return PaperPcWhGetBinaryValue(name, buffer, size); }
inline BOOL Wh_SetBinaryValue(PCWSTR name, const void* buffer, size_t size) { return PaperPcWhSetBinaryValue(name, buffer, size); }
inline BOOL Wh_SetFunctionHook(void* target, void* hook, void** original) { return PaperPcWhSetFunctionHook(target, hook, original); }
inline BOOL Wh_RemoveFunctionHook(void* target) { return PaperPcWhRemoveFunctionHook(target); }
inline BOOL Wh_ApplyHookOperations() { return PaperPcWhApplyHookOperations(); }
inline const WH_URL_CONTENT* Wh_GetUrlContent(PCWSTR url, const void* options) { return PaperPcWhGetUrlContent(url, reinterpret_cast<const WH_URL_CONTENT* const*>(options)); }
inline void Wh_FreeUrlContent(const WH_URL_CONTENT* content) { PaperPcWhFreeUrlContent(content); }

typedef LRESULT (CALLBACK* PAPERPC_SUBCLASSPROC)(HWND, UINT, WPARAM, LPARAM, UINT_PTR, DWORD_PTR);
BOOL PaperPcSetWindowSubclass(HWND hWnd, PAPERPC_SUBCLASSPROC pfnSubclass, UINT_PTR uIdSubclass, DWORD_PTR dwRefData);
BOOL PaperPcRemoveWindowSubclass(HWND hWnd, PAPERPC_SUBCLASSPROC pfnSubclass, UINT_PTR uIdSubclass);
LRESULT PaperPcDefSubclassProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam);

inline BOOL InternalWh_HookSymbols_Wrapper(HMODULE, const WH_SYMBOL_HOOK*, size_t, const WH_HOOK_SYMBOLS_OPTIONS*) { return FALSE; }

