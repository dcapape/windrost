@echo off
rem Builds Venus, the Vulkan driver of Mesa for virtual machines, for mi-os: vulkan_virtio.dll.
rem   mesa\build.cmd <folder for the result> [folder for the tools and the code]
rem It needs git and Python. The compiler and the rest are downloaded to the second folder, which is
rem the current one if it is not given, and stay there for the next time.
setlocal enabledelayedexpansion

if "%~1" equ "" echo Usage: mesa\build.cmd ^<folder for the result^> [folder for the tools] & exit /b 1
set OUTPUT=%~f1
set HERE=%~dp0
if "%~2" neq "" (
  if not exist "%~2" mkdir "%~2"
  cd /d "%~2" || exit /b 1
)
rem The same version as the other parts of Mesa in components.txt.
set MESA=mesa-26.3.3
set MESA_SHA256=36d5dd6f96244ceb3ab27e93cd20da63c8c57800151d032955d4d7adc81df025
set CLANG_VERSION=20261215
set CLANG=llvm-mingw-%CLANG_VERSION%-ucrt-x86_64
set CLANG_SHA256=3a8a99a53ba23f48e8f9c41214e3170a97aeb1b0b7d9dd2eb4e2c514669a2797
rem Newer ones fail when several files are built at once.
set BISON=win_flex_bison-2.5.24
set BISON_SHA256=39c6086ce211d5415500acc5ed2d8939861ca1696aee48909c7f6daf5122b505

call :get %CLANG%.zip %CLANG_SHA256% https://github.com/mstorsjo/llvm-mingw/releases/download/%CLANG_VERSION% || exit /b 1
if not exist %CLANG% tar.exe -xf downloads\%CLANG%.zip || exit /b 1
call :get %BISON%.zip %BISON_SHA256% https://github.com/lexxmark/winflexbison/releases/download/v2.5.24 || exit /b 1
if not exist winflexbison (
  mkdir winflexbison
  tar.exe -xf downloads\%BISON%.zip -C winflexbison || exit /b 1
)
if not exist python\Scripts\python3.exe (
  python.exe -m venv python || exit /b 1
  python\Scripts\python.exe -m pip install --quiet meson ninja packaging mako pyyaml || exit /b 1
  copy /y python\Scripts\python.exe python\Scripts\python3.exe >nul || exit /b 1
)
set PATH=%CD%\%CLANG%\bin;%CD%\python\Scripts;%CD%\winflexbison;%PATH%
set CC=clang
set CXX=clang++

call :get %MESA%.tar.xz %MESA_SHA256% https://archive.mesa3d.org || exit /b 1
if exist %MESA% rd /s /q %MESA%
rem A few links to files of format cannot be created: what matters is checked below.
tar.exe -xf downloads\%MESA%.tar.xz 2>nul
copy /y "%HERE%vn_renderer_mios.c" %MESA%\src\virtio\vulkan\ >nul || exit /b 1
rem Outside any repository, or git would skip what is not in this one.
set GIT_CEILING_DIRECTORIES=%CD%
pushd %MESA%
git.exe --git-dir=none apply "%HERE%venus.patch" || exit /b 1
popd

if exist venus-build rd /s /q venus-build
meson.exe setup venus-build %MESA% ^
  --default-library=static ^
  -Dbuildtype=release ^
  -Db_ndebug=true ^
  -Dc_link_args=-static ^
  -Dcpp_link_args=-static ^
  -Dllvm=disabled ^
  -Dplatforms=windows ^
  -Dvideo-codecs= ^
  -Dgallium-drivers= ^
  -Dvulkan-drivers=virtio ^
  -Dopengl=false ^
  -Dgles1=disabled ^
  -Dgles2=disabled ^
  -Degl=disabled || exit /b 1
ninja.exe -C venus-build src/virtio/vulkan/libvulkan_virtio.dll || exit /b 1

if not exist "%OUTPUT%" mkdir "%OUTPUT%"
llvm-strip.exe -o "%OUTPUT%\vulkan_virtio.dll" venus-build\src\virtio\vulkan\libvulkan_virtio.dll || exit /b 1
copy /y %MESA%\licenses\MIT "%OUTPUT%\LICENSE.txt" >nul || exit /b 1
exit /b 0

:get
rem <file> <SHA-256> <where it is>
if not exist downloads mkdir downloads
if not exist downloads\%1 curl.exe -sfLo downloads\%1 %3/%1 || exit /b 1
certutil.exe -hashfile downloads\%1 SHA256 | findstr.exe /i /x %2 >nul || (
  echo %1 is not the expected one
  exit /b 1
)
exit /b 0
