-- o.bind("SUPER + H", nil, "voxtype record toggle")
-- o.bind("SUPER + PERIOD", nil, "omarchy-shell shell toggle omarchy.emojis")

-- Voice dictation (voxtype, Whisper large-v3-turbo on Vulkan GPU): tap Right Ctrl to toggle
o.bind("CTRL + Control_R", "Toggle dictation", "voxtype record toggle", { release = true })
