#pragma once
#include <windhawk_api.h>
#include <commctrl.h>
#include <algorithm>
#include <initializer_list>
#include <memory>
#include <string_view>
#include <type_traits>

namespace WindhawkUtils {
struct SYMBOL_HOOK {
    template <typename Prototype>
    SYMBOL_HOOK(std::initializer_list<std::wstring_view>, Prototype**, Prototype* = nullptr, bool = false) {}
    template <typename Prototype>
    SYMBOL_HOOK(std::initializer_list<std::wstring_view>, std::nullptr_t, Prototype* = nullptr, bool = false) {}
    SYMBOL_HOOK() = default;
    const struct { PCWSTR string; size_t length; }* symbols = nullptr;
    size_t symbolsCount = 0;
    void** pOriginalFunction = nullptr;
    void* hookFunction = nullptr;
    bool optional = false;
};

inline bool HookSymbols(HMODULE, const SYMBOL_HOOK*, size_t, const WH_HOOK_SYMBOLS_OPTIONS* = nullptr) { return false; }

using WH_SUBCLASSPROC = LRESULT(CALLBACK*)(HWND, UINT, WPARAM, LPARAM, DWORD_PTR);

template <typename Prototype>
BOOL SetFunctionHook(Prototype* targetFunction, Prototype* hookFunction, Prototype** originalFunction) {
    return Wh_SetFunctionHook(reinterpret_cast<void*>(targetFunction), reinterpret_cast<void*>(hookFunction), reinterpret_cast<void**>(originalFunction));
}
template <typename Prototype>
BOOL SetFunctionHook(Prototype* targetFunction, Prototype* hookFunction, std::nullptr_t) {
    return Wh_SetFunctionHook(reinterpret_cast<void*>(targetFunction), reinterpret_cast<void*>(hookFunction), nullptr);
}

namespace detail {
inline UINT GetSubclassRegisteredMsg() {
    static UINT subclassRegisteredMsg = RegisterWindowMessage(L"PaperPC_SetWindowSubclassFromAnyThread_" WH_MOD_ID);
    return subclassRegisteredMsg;
}
inline LRESULT WINAPI SubclassProcWrapper(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam, UINT_PTR uIdSubclass, DWORD_PTR dwRefData) {
    if (uMsg == WM_NCDESTROY || (uMsg == GetSubclassRegisteredMsg() && !wParam && (UINT_PTR)lParam == uIdSubclass)) {
        PaperPcRemoveWindowSubclass(hWnd, SubclassProcWrapper, uIdSubclass);
    }
    auto pfnSubclass = (WH_SUBCLASSPROC)uIdSubclass;
    return pfnSubclass(hWnd, uMsg, wParam, lParam, dwRefData);
}
struct SET_WINDOW_SUBCLASS_FROM_ANY_THREAD_PARAM {
    SUBCLASSPROC pfnSubclass; UINT_PTR uIdSubclass; DWORD_PTR dwRefData; BOOL result;
};
inline LRESULT WINAPI CallWndProcToSetWindowSubclass(int nCode, WPARAM wParam, LPARAM lParam) {
    if (nCode == HC_ACTION) {
        const CWPSTRUCT* cwp = (const CWPSTRUCT*)lParam;
        if (cwp->message == GetSubclassRegisteredMsg() && cwp->wParam) {
            auto* param = (SET_WINDOW_SUBCLASS_FROM_ANY_THREAD_PARAM*)cwp->lParam;
            param->result = PaperPcSetWindowSubclass(cwp->hwnd, param->pfnSubclass, param->uIdSubclass, param->dwRefData);
        }
    }
    return CallNextHookEx(nullptr, nCode, wParam, lParam);
}
}
inline BOOL SetWindowSubclassFromAnyThread(HWND hWnd, WH_SUBCLASSPROC pfnSubclass, DWORD_PTR dwRefData) {
    DWORD dwThreadId = GetWindowThreadProcessId(hWnd, nullptr);
    if (dwThreadId == 0) return FALSE;
    if (dwThreadId == GetCurrentThreadId()) return PaperPcSetWindowSubclass(hWnd, detail::SubclassProcWrapper, (UINT_PTR)pfnSubclass, dwRefData);
    HHOOK hook = SetWindowsHookEx(WH_CALLWNDPROC, detail::CallWndProcToSetWindowSubclass, nullptr, dwThreadId);
    if (!hook) return FALSE;
    detail::SET_WINDOW_SUBCLASS_FROM_ANY_THREAD_PARAM param{detail::SubclassProcWrapper, (UINT_PTR)pfnSubclass, dwRefData, FALSE};
    SendMessage(hWnd, detail::GetSubclassRegisteredMsg(), TRUE, (WPARAM)&param);
    UnhookWindowsHookEx(hook);
    return param.result;
}
inline void RemoveWindowSubclassFromAnyThread(HWND hWnd, WH_SUBCLASSPROC pfnSubclass) {
    SendMessage(hWnd, detail::GetSubclassRegisteredMsg(), FALSE, (LPARAM)pfnSubclass);
}
}
