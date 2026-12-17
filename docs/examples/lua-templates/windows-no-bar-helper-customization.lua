return {
  schema_version = 1,
  theme = { mode = "system" },
  image = { fit = "cover" },
  widgets = { "windows-no-bar-helper" },
  widget_options = {
    ["windows-no-bar-helper"] = {
      side = "right",
      width = 280,
      height = 560,
      font_family = "Segoe UI",
      font_size = 14,
      require_fullscreen = false,
      edge_trigger_px = 24,
      apps = "trash=Recycle Bin=builtin:trash|screenshot=Last screenshot=builtin:last_screenshot|notepad=Notepad=notepad.exe",
      icons = "trash=T|screenshot=S|notepad=N"
    }
  }
}
