@echo off
rem Builds the Vulkan drivers of Mesa for windrost: Venus, that of virtual machines (vulkan_virtio.dll in
rem the folder venus), and RADV, that of AMD cards (vulkan_radeon.dll in the folder radv).
rem   mesa\build.cmd <folder for the results> [folder for the tools and the code]
rem It needs git and Python. The compiler and the rest are downloaded to the second folder, which is
rem the current one if it is not given, and stay there for the next time.
setlocal enabledelayedexpansion

if "%~1" equ "" echo Usage: mesa\build.cmd ^<folder for the results^> [folder for the tools] & exit /b 1
set OUTPUT=%~f1
set HERE=%~dp0
if "%~2" neq "" (
  if not exist "%~2" mkdir "%~2"
  cd /d "%~2" || exit /b 1
)
rem The same version as the other parts of Mesa in components.txt.
set MESA=mesa-26.3.3
set MESA_SHA256=36d5dd6f96244ceb3ab27e93cd20da63c8c57800151d032955d4d7adc81df025
rem The one that Mesa asks for in subprojects\libdrm.wrap.
set DRM=libdrm-2.4.133
set DRM_SHA256=fc68f9d0ba2ea63c9432a299e14fea09fad7a8a66e8039fcd7802ca59f77b4f5
set CLANG_VERSION=20261215
set CLANG=llvm-mingw-%CLANG_VERSION%-ucrt-x86_64
set CLANG_SHA256=3a8a99a53ba23f48e8f9c41214e3170a97aeb1b0b7d9dd2eb4e2c514669a2797
rem Newer ones fail when several files are built at once.
set BISON=win_flex_bison-2.5.24
set BISON_SHA256=39c6086ce211d5415500acc5ed2d8939861ca1696aee48909c7f6daf5122b505
set GLSLANG_VERSION=16.7.0
set GLSLANG=glslang-%GLSLANG_VERSION%-windows-x86_64-release
set GLSLANG_SHA256=33ac52645145fe2f31f4d7bd451d9b5b8843a38d43efb8945aab49cc9fe28ae1

call :get %CLANG%.zip %CLANG_SHA256% https://github.com/mstorsjo/llvm-mingw/releases/download/%CLANG_VERSION% || exit /b 1
if not exist %CLANG% %SystemRoot%\System32\tar.exe -xf downloads\%CLANG%.zip || exit /b 1
call :get %BISON%.zip %BISON_SHA256% https://github.com/lexxmark/winflexbison/releases/download/v2.5.24 || exit /b 1
if not exist winflexbison (
  mkdir winflexbison
  %SystemRoot%\System32\tar.exe -xf downloads\%BISON%.zip -C winflexbison || exit /b 1
)
call :get %GLSLANG%.zip %GLSLANG_SHA256% https://github.com/KhronosGroup/glslang/releases/download/%GLSLANG_VERSION% || exit /b 1
if not exist glslang\bin\glslangValidator.exe (
  if not exist glslang mkdir glslang
  %SystemRoot%\System32\tar.exe -xf downloads\%GLSLANG%.zip -C glslang || exit /b 1
  copy /y glslang\bin\glslang.exe glslang\bin\glslangValidator.exe >nul || exit /b 1
)
if not exist python\Scripts\python3.exe (
  python.exe -m venv python || exit /b 1
  python\Scripts\python.exe -m pip install --quiet meson ninja packaging mako pyyaml || exit /b 1
  copy /y python\Scripts\python.exe python\Scripts\python3.exe >nul || exit /b 1
)
set PATH=%CD%\%CLANG%\bin;%CD%\python\Scripts;%CD%\winflexbison;%CD%\glslang\bin;%PATH%
set CC=clang
set CXX=clang++

call :get %MESA%.tar.xz %MESA_SHA256% https://archive.mesa3d.org || exit /b 1
call :get %DRM%.tar.xz %DRM_SHA256% https://dri.freedesktop.org/libdrm || exit /b 1
if exist %MESA% rd /s /q %MESA%
rem A few links to files of format cannot be created: what matters is checked below.
%SystemRoot%\System32\tar.exe -xf downloads\%MESA%.tar.xz 2>nul
copy /y "%HERE%vn_renderer_mios.c" %MESA%\src\virtio\vulkan\ >nul || exit /b 1
rem Outside any repository, or git would skip what is not in this one.
set GIT_CEILING_DIRECTORIES=%CD%
pushd %MESA%
git.exe --git-dir=none apply "%HERE%venus.patch" "%HERE%radv.patch" || exit /b 1
rem Only its part for amdgpu is used, on the system part that is in our folder.
%SystemRoot%\System32\tar.exe -xf ..\downloads\%DRM%.tar.xz -C subprojects ^
  %DRM%/amdgpu %DRM%/include %DRM%/xf86drm.h %DRM%/xf86drmMode.h %DRM%/libdrm_macros.h ^
  %DRM%/util_double_list.h %DRM%/util_math.h %DRM%/xf86atomic.h || exit /b 1
xcopy.exe /e /y /q "%HERE%libdrm" subprojects\%DRM%\ >nul || exit /b 1
popd
rem What RADV compiles is kept for the next time with this mark: it has to change when RADV does.
set PATCH=
for /f "skip=1" %%h in ('certutil.exe -hashfile "%HERE%radv.patch" SHA256') do if not defined PATCH set PATCH=%%h

call :build venus-build src/virtio/vulkan/libvulkan_virtio.dll "-Dvulkan-drivers=virtio" || exit /b 1
call :build radv-build src/amd/vulkan/vulkan_radeon.dll ^
  "-Dvulkan-drivers=amd -Dallow-fallback-for=libdrm -Dradv-build-id=%MESA_SHA256%%PATCH%" || exit /b 1
call :leave venus vulkan_virtio.dll venus-build\src\virtio\vulkan\libvulkan_virtio.dll || exit /b 1
call :leave radv vulkan_radeon.dll radv-build\src\amd\vulkan\vulkan_radeon.dll || exit /b 1
exit /b 0

:build
rem <folder> <what to build> <its own options>
if exist %1 rd /s /q %1
meson.exe setup %1 %MESA% ^
  --default-library=static ^
  -Dbuildtype=release ^
  -Db_ndebug=true ^
  -Dc_link_args=-static ^
  -Dcpp_link_args=-static ^
  -Dllvm=disabled ^
  -Dplatforms=windows ^
  -Dvideo-codecs= ^
  -Dgallium-drivers= ^
  -Dopengl=false ^
  -Dgles1=disabled ^
  -Dgles2=disabled ^
  -Degl=disabled %~3 || exit /b 1
ninja.exe -C %1 %2 || exit /b 1
exit /b 0

:leave
rem <folder> <name> <what was built>
if not exist "%OUTPUT%\%1" mkdir "%OUTPUT%\%1"
llvm-strip.exe -o "%OUTPUT%\%1\%2" %3 || exit /b 1
copy /y %MESA%\licenses\MIT "%OUTPUT%\%1\LICENSE.txt" >nul || exit /b 1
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
