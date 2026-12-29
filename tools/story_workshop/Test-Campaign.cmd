@echo off
setlocal
pushd "%~dp0"
chcp 65001 >nul
set "OREO_STUDIO_VOICE_VOLUME=0"
set "BOOK=Storywatch"
if exist "%~dp0Mods\PolarChronicle\Story.json" set "BOOK=PolarChronicle"
"%~dp0Tools\runtime\python.exe" -I -S -B "%~dp0Tools\live\rehearse.py" --kit "%~dp0." --project "%BOOK%" --test-campaign
set "RESULT=%ERRORLEVEL%"
if not "%RESULT%"=="0" echo Check the campaign report above.
if not defined OREO_STORY_BATCH pause
popd
exit /b %RESULT%
