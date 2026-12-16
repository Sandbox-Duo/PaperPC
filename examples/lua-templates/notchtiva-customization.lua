return {
  schema_version = 1,
  theme = { mode = "system" },
  image = { fit = "cover" },
  plugins = { "notchtiva" },
  widget_options = {
    notchtiva = {
      scale_percent = 110,
      alignment = "center",
      offset_x = 0,
      offset_y = 0,
      hidden_tabs = "agents",
      tab_order = "music,web,notifications,widgets,shelf,clipboard,controls,launcher,calls,agents,transcribe",
      bar_style = "wave",
      theme = "obsidian"
    }
  }
}
