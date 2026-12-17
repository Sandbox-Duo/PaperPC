//! Utilitários para os scripts Lua que acompanham os mods PaperPC.

use mlua::Lua;

/// Compila o código sem o executar: serve para validar `config.lua` no editor
/// integrado antes de o guardar ou injetar no processo alvo.
pub fn check_lua_syntax(source: &str) -> Result<(), String> {
    let lua = Lua::new();
    lua.load(source)
        .into_function()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Template criado quando o utilizador abre o editor de um mod que ainda não
/// tem `config.lua`. O script corre dentro do processo alvo com `settings`,
/// `engine.log`, `engine.hook_function` e `engine.resolve_symbol` disponíveis.
pub fn config_template(mod_id: &str) -> String {
    format!(
        "-- config.lua do mod {mod_id}\n\
         -- Altera definições e/ou regista hooks adicionais. Corre no motor nativo PaperPC.\n\
         -- Exemplos:\n\
         -- settings.meu_valor = 42\n\
         -- engine.log(\"config.lua carregado\")\n\
         -- engine.hook_function(\"GetOpenFileNameW\", function(args)\n\
         --     -- devolve nil para chamar a original, ou um valor para a bloquear\n\
         --     return nil\n\
         -- end)\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_lua() {
        assert!(check_lua_syntax("settings.x = 1\nengine.log(\"ok\")\n").is_ok());
        assert!(check_lua_syntax(&config_template("teste")).is_ok());
    }

    #[test]
    fn rejects_invalid_lua() {
        let error = check_lua_syntax("if settings.x then").unwrap_err();
        assert!(!error.is_empty());
    }
}
