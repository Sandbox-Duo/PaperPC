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
      theme = "obsidian",
      search_enabled = true,
      search_desktop = true,
      search_program_files = true,
      search_c_root = true,
      search_background = "#17191f",
      search_text = "#f5f6fa",
      search_accent = "#79a8ff"
    }
  }
}
