// ==PaperPCMod==
// @id              paperpc-new-mod
// @name            PaperPC New Mod
// @description     Describe what your mod does.
// @version         0.1.0
// @author          Your Name
// @github          https://github.com/your-name
// @homepage        https://example.com/
// @include         notepad.exe
// @architecture    x86-64
// @compilerOptions -lcomdlg32
// @license         MIT
// ==/PaperPCMod==

// ==PaperPCModReadme==
/*
# PaperPC New Mod

Describe here what your mod changes and how to use it. Markdown is supported
in the PaperPC details view (headings, lists, links and images).

- Target process: `notepad.exe` (edit `@include` above)
- API prefix: `PaperPC_*` (the `Wh_*` Windhawk names are also accepted)
- Hook functions with `PaperPC_SetFunctionHook`
*/
// ==/PaperPCModReadme==

// ==PaperPCModSettings==
/*
- enabled: true
  $name: Enabled
  $description: Enable or disable this mod's behavior.
- message: "Hello from PaperPC"
  $name: Message
  $description: Text used by the example hook.
*/
// ==/PaperPCModSettings==

#include <windows.h>

struct {
    BOOL enabled;
    PCWSTR message;
} settings;

using MessageBoxWHook_t = decltype(&MessageBoxW);
MessageBoxWHook_t MessageBoxW_Original;

int WINAPI MessageBoxW_Hook(HWND hWnd, LPCWSTR lpText, LPCWSTR lpCaption, UINT uType) {
    PaperPC_Log(L"MessageBoxW_Hook: %s", lpText ? lpText : L"");
    if (settings.enabled) {
        return MessageBoxW_Original(hWnd, settings.message, lpCaption, uType);
    }
    return MessageBoxW_Original(hWnd, lpText, lpCaption, uType);
}

void LoadSettings() {
    settings.enabled = PaperPC_GetBoolSetting(L"enabled", TRUE);
    PCWSTR message = PaperPC_GetStringSetting(L"message", L"Hello from PaperPC");
    settings.message = message;
}

BOOL PaperPC_ModInit() {
    PaperPC_Log(L"Init");
    LoadSettings();
    HMODULE user32 = GetModuleHandleW(L"user32.dll");
    if (!user32) {
        return FALSE;
    }
    auto target = GetProcAddress(user32, "MessageBoxW");
    if (target) {
        PaperPC_SetFunctionHook(
            (void*)target,
            (void*)MessageBoxW_Hook,
            (void**)&MessageBoxW_Original);
    }
    return TRUE;
}

void PaperPC_ModUninit() {
    PaperPC_Log(L"Uninit");
}

void PaperPC_ModSettingsChanged() {
    PaperPC_Log(L"SettingsChanged");
    LoadSettings();
}
