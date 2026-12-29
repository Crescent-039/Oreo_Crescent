@echo off
setlocal
pushd "%~dp0"
set "OREO_STUDIO_VOICE_VOLUME=0"
"%~dp0Tools\runtime\python.exe" -I -S -B "%~dp0Tools\live\rehearse.py" --kit "%~dp0." --project Storywatch
if errorlevel 1 pause
popd
endlocal
