-- Exemplo de wallpaper MP4 com opções configuráveis em Lua (schema_version = 1).
-- O caminho é local; ajusta-o antes de aplicar com:
--   paperpc config apply examples/wallpaper-mp4.lua
return {
    schema_version = 1,
    theme = { mode = "dark" },
    wallpaper = {
        path = "C:\\Videos\\wallpaper.mp4",
        display = "all",
        placement = "fill",
        fps = 30,
        quality = "optimized",
        gpu = "auto",
        sound = false,
        volume = 70,
        effect = "aurora",
        decode = "auto",
        prescale = false,
    },
    widgets = {},
    plugins = {},
}
