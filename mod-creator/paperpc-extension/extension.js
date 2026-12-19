const vscode = require('vscode');
const fs = require('fs');
const path = require('path');

const TEMPLATE = `"// ==PaperPCMod==\n// @id              paperpc-new-mod\n// @name            PaperPC New Mod\n// @description     Describe what your mod does.\n// @version         0.1.0\n// @author          Your Name\n// @github          https://github.com/your-name\n// @homepage        https://example.com/\n// @include         notepad.exe\n// @architecture    x86-64\n// @compilerOptions -lcomdlg32\n// @license         MIT\n// ==/PaperPCMod==\n\n// ==PaperPCModReadme==\n/*\n# PaperPC New Mod\n\nDescribe here what your mod changes and how to use it. Markdown is supported\nin the PaperPC details view (headings, lists, links and images).\n\n- Target process: `notepad.exe` (edit `@include` above)\n- API prefix: `PaperPC_*` (the `Wh_*` Windhawk names are also accepted)\n- Hook functions with `PaperPC_SetFunctionHook`\n*/\n// ==/PaperPCModReadme==\n\n// ==PaperPCModSettings==\n/*\n- enabled: true\n  $name: Enabled\n  $description: Enable or disable this mod's behavior.\n- message: \"Hello from PaperPC\"\n  $name: Message\n  $description: Text used by the example hook.\n*/\n// ==/PaperPCModSettings==\n\n#include <windows.h>\n\nstruct {\n    BOOL enabled;\n    PCWSTR message;\n} settings;\n\nusing MessageBoxWHook_t = decltype(&MessageBoxW);\nMessageBoxWHook_t MessageBoxW_Original;\n\nint WINAPI MessageBoxW_Hook(HWND hWnd, LPCWSTR lpText, LPCWSTR lpCaption, UINT uType) {\n    PaperPC_Log(L\"MessageBoxW_Hook: %s\", lpText ? lpText : L\"\");\n    if (settings.enabled) {\n        return MessageBoxW_Original(hWnd, settings.message, lpCaption, uType);\n    }\n    return MessageBoxW_Original(hWnd, lpText, lpCaption, uType);\n}\n\nvoid LoadSettings() {\n    settings.enabled = PaperPC_GetBoolSetting(L\"enabled\", TRUE);\n    PCWSTR message = PaperPC_GetStringSetting(L\"message\", L\"Hello from PaperPC\");\n    settings.message = message;\n}\n\nBOOL PaperPC_ModInit() {\n    PaperPC_Log(L\"Init\");\n    LoadSettings();\n    HMODULE user32 = GetModuleHandleW(L\"user32.dll\");\n    if (!user32) {\n        return FALSE;\n    }\n    auto target = GetProcAddress(user32, \"MessageBoxW\");\n    if (target) {\n        PaperPC_SetFunctionHook(\n            (void*)target,\n            (void*)MessageBoxW_Hook,\n            (void**)&MessageBoxW_Original);\n    }\n    return TRUE;\n}\n\nvoid PaperPC_ModUninit() {\n    PaperPC_Log(L\"Uninit\");\n}\n\nvoid PaperPC_ModSettingsChanged() {\n    PaperPC_Log(L\"SettingsChanged\");\n    LoadSettings();\n}\n"`;

function activate(context) {
  context.subscriptions.push(vscode.commands.registerCommand('paperpc.createMod', () => {
    const panel = vscode.window.createWebviewPanel('paperpcModCreator', 'PaperPC Mod Creator', vscode.ViewColumn.One, { enableScripts: true, retainContextWhenHidden: true });
    panel.webview.html = getHtml(panel.webview, context.extensionUri);
    panel.webview.onDidReceiveMessage(async (message) => {
      try {
        if (message.type === 'save') {
          const target = await vscode.window.showSaveDialog({ filters: { 'PaperPC/Windhawk mod': ['wh.cpp', 'cpp'] }, saveLabel: 'Guardar mod PaperPC' });
          if (!target) return;
          fs.writeFileSync(target.fsPath, message.source, 'utf8');
          panel.webview.postMessage({ type: 'status', text: 'Guardado em ' + target.fsPath, ok: true });
        } else if (message.type === 'saveSettings') {
          const target = await vscode.window.showSaveDialog({ filters: { 'PaperPC mod': ['wh.cpp', 'cpp'] }, saveLabel: 'Guardar mod PaperPC' });
          if (!target) return;
          fs.writeFileSync(target.fsPath, message.source, 'utf8');
          panel.webview.postMessage({ type: 'status', text: 'Mod guardado; importa-o na página Mods do PaperPC.', ok: true });
        }
      } catch (error) {
        panel.webview.postMessage({ type: 'status', text: 'Erro: ' + error.message, ok: false });
      }
    });
  }));
}

function escapeJs(text) { return JSON.stringify(text); }

function getHtml() {
  return `<!doctype html><html><head><meta charset="utf-8"><style>
  body{font-family:Segoe UI,sans-serif;background:#161a23;color:#f1f5fb;margin:0;padding:24px}
  h1{font-size:20px;margin:0 0 6px} .sub{color:#a7b1c2;font-size:12px;margin-bottom:16px}
  .tabs{display:flex;gap:8px;margin-bottom:14px}.tab{padding:6px 12px;border-radius:8px;background:#1d222c;cursor:pointer;border:1px solid #2b3342}
  .tab.active{background:#1e3a5f;border-color:#3b82f6;color:#93c5fd}
  .grid{display:grid;grid-template-columns:130px 1fr;gap:8px;align-items:center;margin-bottom:14px}
  input,textarea{width:100%;box-sizing:border-box;background:#0f1117;color:#f1f5fb;border:1px solid #2b3342;border-radius:8px;padding:8px;font-family:Consolas,monospace}
  textarea{min-height:340px;resize:vertical}
  button{background:#3b82f6;color:#fff;border:0;border-radius:8px;padding:9px 16px;font-weight:600;cursor:pointer;margin-right:8px}
  button.secondary{background:#252c39;color:#dbeafe}.status{margin-top:12px;font-size:12px;color:#a7b1c2}.status.err{color:#fca5a5}.hidden{display:none}
  </style></head><body>
  <h1>Criar mod PaperPC</h1>
  <div class="sub">Template PaperPC Mod Creator (adaptado do windhawk-vscode). Aceita <code>PaperPC_*</code> e <code>Wh_*</code>; importar no PaperPC nunca ativa automaticamente.</div>
  <div class="tabs"><div class="tab active" data-tab="meta">Metadados</div><div class="tab" data-tab="code">Código</div><div class="tab" data-tab="settings">Definições</div><div class="tab" data-tab="readme">README</div></div>
  <div id="meta"><div class="grid">
    <label>ID</label><input id="id" value="paperpc-new-mod">
    <label>Nome</label><input id="name" value="PaperPC New Mod">
    <label>Descrição</label><input id="description" value="Describe what your mod does.">
    <label>Autor</label><input id="author" value="Your Name">
    <label>Processo alvo</label><input id="include" value="notepad.exe">
  </div><button id="applyMeta">Aplicar ao template</button><button id="reset" class="secondary">Repor template</button></div>
  <div id="code" class="hidden"><textarea id="source"></textarea></div>
  <div id="settings" class="hidden"><textarea id="settingsEditor"></textarea></div>
  <div id="readme" class="hidden"><textarea id="readmeEditor"></textarea></div>
  <div style="margin-top:14px"><button id="save">Guardar .wh.cpp</button><button id="validate" class="secondary">Validar</button></div>
  <div id="status" class="status"></div>
  <script>
  const vscode = acquireVsCodeApi();
  const TEMPLATE = "// ==PaperPCMod==\n// @id              paperpc-new-mod\n// @name            PaperPC New Mod\n// @description     Describe what your mod does.\n// @version         0.1.0\n// @author          Your Name\n// @github          https://github.com/your-name\n// @homepage        https://example.com/\n// @include         notepad.exe\n// @architecture    x86-64\n// @compilerOptions -lcomdlg32\n// @license         MIT\n// ==/PaperPCMod==\n\n// ==PaperPCModReadme==\n/*\n# PaperPC New Mod\n\nDescribe here what your mod changes and how to use it. Markdown is supported\nin the PaperPC details view (headings, lists, links and images).\n\n- Target process: `notepad.exe` (edit `@include` above)\n- API prefix: `PaperPC_*` (the `Wh_*` Windhawk names are also accepted)\n- Hook functions with `PaperPC_SetFunctionHook`\n*/\n// ==/PaperPCModReadme==\n\n// ==PaperPCModSettings==\n/*\n- enabled: true\n  $name: Enabled\n  $description: Enable or disable this mod's behavior.\n- message: \"Hello from PaperPC\"\n  $name: Message\n  $description: Text used by the example hook.\n*/\n// ==/PaperPCModSettings==\n\n#include <windows.h>\n\nstruct {\n    BOOL enabled;\n    PCWSTR message;\n} settings;\n\nusing MessageBoxWHook_t = decltype(&MessageBoxW);\nMessageBoxWHook_t MessageBoxW_Original;\n\nint WINAPI MessageBoxW_Hook(HWND hWnd, LPCWSTR lpText, LPCWSTR lpCaption, UINT uType) {\n    PaperPC_Log(L\"MessageBoxW_Hook: %s\", lpText ? lpText : L\"\");\n    if (settings.enabled) {\n        return MessageBoxW_Original(hWnd, settings.message, lpCaption, uType);\n    }\n    return MessageBoxW_Original(hWnd, lpText, lpCaption, uType);\n}\n\nvoid LoadSettings() {\n    settings.enabled = PaperPC_GetBoolSetting(L\"enabled\", TRUE);\n    PCWSTR message = PaperPC_GetStringSetting(L\"message\", L\"Hello from PaperPC\");\n    settings.message = message;\n}\n\nBOOL PaperPC_ModInit() {\n    PaperPC_Log(L\"Init\");\n    LoadSettings();\n    HMODULE user32 = GetModuleHandleW(L\"user32.dll\");\n    if (!user32) {\n        return FALSE;\n    }\n    auto target = GetProcAddress(user32, \"MessageBoxW\");\n    if (target) {\n        PaperPC_SetFunctionHook(\n            (void*)target,\n            (void*)MessageBoxW_Hook,\n            (void**)&MessageBoxW_Original);\n    }\n    return TRUE;\n}\n\nvoid PaperPC_ModUninit() {\n    PaperPC_Log(L\"Uninit\");\n}\n\nvoid PaperPC_ModSettingsChanged() {\n    PaperPC_Log(L\"SettingsChanged\");\n    LoadSettings();\n}\n";
  const $ = (id) => document.getElementById(id);
  let source = TEMPLATE; let tab = 'meta';
  function extract(source, kind) {
    for (const prefix of ['PaperPC','Windhawk']) {
      const start = source.indexOf('==' + prefix + kind + '==');
      if (start < 0) continue;
      const open = source.indexOf('/*', start); const close = source.indexOf('*/', open + 2);
      if (open >= 0 && close >= 0) return source.slice(open + 2, close).trim();
    }
    return '';
  }
  function replaceBlock(source, kind, body) {
    for (const prefix of ['PaperPC','Windhawk']) {
      const start = source.indexOf('==' + prefix + kind + '==');
      if (start < 0) continue;
      const open = source.indexOf('/*', start); const close = source.indexOf('*/', open + 2);
      if (open >= 0 && close >= 0) return source.slice(0, open + 2) + '\\n' + body + '\\n' + source.slice(close);
    }
    return source;
  }
  function syncFieldsFromSource() { $('settingsEditor').value = extract(source,'ModSettings'); $('readmeEditor').value = extract(source,'ModReadme'); }
  function showTab(name) {
    tab = name;
    document.querySelectorAll('.tab').forEach(el => el.classList.toggle('active', el.dataset.tab === name));
    for (const id of ['meta','code','settings','readme']) $(id).classList.toggle('hidden', id !== name);
    if (name === 'settings') $('settingsEditor').value = extract(source,'ModSettings');
    if (name === 'readme') $('readmeEditor').value = extract(source,'ModReadme');
    if (name === 'code') $('source').value = source;
  }
  function renderTemplate() {
    source = TEMPLATE.replace('paperpc-new-mod', $('id').value.trim() || 'paperpc-new-mod')
      .replace('PaperPC New Mod', $('name').value.trim() || 'PaperPC New Mod')
      .replace('Describe what your mod does.', $('description').value.trim() || 'Describe what your mod does.')
      .replace('Your Name', $('author').value.trim() || 'Your Name')
      .replace('notepad.exe', $('include').value.trim() || 'notepad.exe');
    $('source').value = source; syncFieldsFromSource(); $('status').textContent = 'Template atualizado.';
  }
  $('applyMeta').onclick = renderTemplate;
  $('reset').onclick = () => { source = TEMPLATE; $('source').value = source; syncFieldsFromSource(); $('status').textContent = 'Template original reposto.'; };
  document.querySelectorAll('.tab').forEach(el => el.onclick = () => showTab(el.dataset.tab));
  $('source').oninput = () => { source = $('source').value; };
  $('settingsEditor').oninput = () => { source = replaceBlock(source,'ModSettings',$('settingsEditor').value); $('source').value = source; };
  $('readmeEditor').oninput = () => { source = replaceBlock(source,'ModReadme',$('readmeEditor').value); $('source').value = source; };
  $('validate').onclick = () => {
    const hasHeader = source.includes('==PaperPCMod==') || source.includes('==WindhawkMod==');
    const hasApi = /(PaperPC_|Wh_)(ModInit|SetFunctionHook)/.test(source);
    const status = $('status'); status.className = 'status' + (hasHeader && hasApi ? '' : ' err');
    status.textContent = hasHeader && hasApi ? 'Válido: cabeçalho e APIs PaperPC_/Wh_ encontrados. Importa na página Mods do PaperPC.' : 'Inválido: falta cabeçalho Mod ou APIs PaperPC_/Wh_.';
    vscode.postMessage({ type: 'status', text: status.textContent, ok: hasHeader && hasApi });
  };
  $('save').onclick = () => { if (tab === 'code') source = $('source').value; vscode.postMessage({ type: 'save', source }); };
  window.addEventListener('message', (e) => { const m = e.data; if (m.type === 'status') { const s = $('status'); s.textContent = m.text; s.className = 'status' + (m.ok ? '' : ' err'); } });
  $('source').value = source; syncFieldsFromSource();
  </script></body></html>`;
}

function deactivate() {}
module.exports = { activate, deactivate };
