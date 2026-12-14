@echo off
REM Launcher mandiri untuk Windows (jalankan di Windows Terminal / cmd).
cd /d "%~dp0"

if not exist "target\release\minecraft-standalone.exe" (
  echo Build pertama kali ^(butuh Rust/cargo^)...
  cargo build --release || (
    echo Build gagal.
    pause
    exit /b 1
  )
)

target\release\minecraft-standalone.exe %*
