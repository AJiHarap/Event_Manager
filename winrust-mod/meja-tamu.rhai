// name: Meja Tamu Monitor
// author: local
// description: Overlay ringan & pintasan cepat untuk memantau project Meja Tamu bahkan saat bermain game (tanpa mencuri fokus game).

// Toggle HUD always-on-top di pojok layar (tanpa mencuri fokus game)
command "Meja Tamu: Toggle HUD Overlay" {
    open("d:\\Downloads\\Production APP\\winrust-mod\\meja-tamu-hud-toggle.vbs")
}

// Ringkasan cepat langsung di notifikasi WinRust
command "Meja Tamu: Status Singkat" {
    say("Meja Tamu", "Fase 2/5 (Event & Tamu) selesai untuk kode & frontend. Berikutnya: Fase 3 (Venue & Denah Kursi).")
}

// Buka web app lokal (Vite dev server)
command "Meja Tamu: Buka Web App" {
    open("http://localhost:5173")
}

// Buka folder project di File Explorer / WinRust Explorer
command "Meja Tamu: Buka Folder Project" {
    open("d:\\Downloads\\Production APP")
}
