@echo off
setlocal
rem Stage the matching Rust test executables as editor-tests.exe and model-tests.exe
rem beside this script with the portable encoder and QA media. Logs stay on the share.
set "QA=%~dp0"
echo incomplete >"%QA%result.txt" || exit /b 1
rem Capture the guest architecture separately from the test executable target.
ver >"%QA%host.log"
echo PROCESSOR_ARCHITECTURE=%PROCESSOR_ARCHITECTURE%>>"%QA%host.log"
echo PROCESSOR_ARCHITEW6432=%PROCESSOR_ARCHITEW6432%>>"%QA%host.log"
set "result=1"
set "work=%TEMP%\omv-audit-%RANDOM%-%RANDOM%"
mkdir "%work%" || exit /b 1
pushd "%work%" || exit /b 1
set "TEMP=%work%"
set "TMP=%work%"
for %%F in (editor-tests.exe model-tests.exe ffmpeg.exe astronaut.png clock-fixture.mkv chiang-continuous.mkv chiang-follower.omv.json) do copy /y "%QA%%%F" . >nul || goto cleanup
ffmpeg.exe -hide_banner -version >"%QA%encoder.log" 2>&1 || goto cleanup
ffmpeg.exe -hide_banner -encoders >>"%QA%encoder.log" 2>&1 || goto cleanup
for %%C in (h264_mf aac libvpx-vp9 libopus gif pam) do findstr /L /C:" %%C " "%QA%encoder.log" >nul || goto cleanup
set "OMV_PERSON_FIXTURE=%work%\astronaut.png"
set "OMV_PERSON_VIDEO=%work%\clock-fixture.mkv"
set "OMV_TRACKED_FOOTAGE_PROJECT=%work%\chiang-follower.omv.json"
set "result=0"
editor-tests.exe --test-threads=4 >"%QA%editor.log" 2>&1 || set "result=1"
editor-tests.exe --ignored --test-threads=1 >"%QA%render.log" 2>&1 || set "result=1"
model-tests.exe --include-ignored --test-threads=1 >"%QA%model.log" 2>&1 || set "result=1"
:cleanup
popd
rmdir /s /q "%work%" || set "result=1"
echo %result% >"%QA%result.txt"
exit /b %result%
