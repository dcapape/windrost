@echo off
setlocal enabledelayedexpansion
set N=0
for %%i in (%*) do set /a N+=1
call :saluda "%~1"
echo %~nx0: !N! nombres
exit /b 0

:saluda
echo Hola, %~1
