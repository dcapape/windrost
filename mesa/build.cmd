@echo off
rem Builds Venus, the Vulkan driver of Mesa for virtual machines, for mi-os: vulkan_virtio.dll.
rem   mesa\build.cmd <folder for the result>
rem It needs Visual Studio with its C++ tools, git, and Python with pip. It is done in the current folder.
setlocal enabledelayedexpansion

set OUTPUT=%~1
if "%OUTPUT%" equ "" echo Usage: mesa\build.cmd ^<folder for the result^> & exit /b 1
set HERE=%~dp0
rem The same version as the other parts of Mesa in components.txt.
set VERSION=26.3.3
set SHA256=36d5dd6f96244ceb3ab27e93cd20da63c8c57800151d032955d4d7adc81df025
set ARCHIVE=mesa-%VERSION%.tar.xz

python.exe -m pip install --quiet meson ninja packaging mako pyyaml || exit /b 1

curl.exe -sfLo %ARCHIVE% https://archive.mesa3d.org/%ARCHIVE% || exit /b 1
certutil.exe -hashfile %ARCHIVE% SHA256 | findstr.exe /i /x %SHA256% >nul || (
  echo The download of Mesa is not the expected one
  exit /b 1
)
if exist mesa-%VERSION% rd /s /q mesa-%VERSION%
tar.exe -xf %ARCHIVE% || exit /b 1
copy /y "%HERE%vn_renderer_mios.c" mesa-%VERSION%\src\virtio\vulkan\ >nul || exit /b 1
git.exe apply --directory=mesa-%VERSION% "%HERE%venus.patch" || exit /b 1

for /f "usebackq tokens=*" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath`) do set VS=%%i
call "%VS%\Common7\Tools\VsDevCmd.bat" -arch=x64 -host_arch=x64 -startdir=none -no_logo || exit /b 1

if exist venus-build rd /s /q venus-build
meson.exe setup venus-build mesa-%VERSION% ^
  --default-library=static ^
  -Dbuildtype=release ^
  -Db_ndebug=true ^
  -Db_vscrt=mt ^
  -Dllvm=disabled ^
  -Dplatforms=windows ^
  -Dvideo-codecs= ^
  -Dgallium-drivers= ^
  -Dvulkan-drivers=virtio ^
  -Dopengl=false ^
  -Dgles1=disabled ^
  -Dgles2=disabled ^
  -Degl=disabled || exit /b 1
ninja.exe -C venus-build src/virtio/vulkan/vulkan_virtio.dll || exit /b 1

if not exist "%OUTPUT%" mkdir "%OUTPUT%"
copy /y venus-build\src\virtio\vulkan\vulkan_virtio.dll "%OUTPUT%" >nul || exit /b 1
copy /y mesa-%VERSION%\licenses\MIT "%OUTPUT%\LICENSE.txt" >nul || exit /b 1
