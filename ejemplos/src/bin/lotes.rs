//! Prueba de los archivos `.bat` y `.cmd`: los mismos en el `cmd` de Windows y en el de
//! mi-os. Los mensajes de error dependen del idioma, así que de ellos solo cuenta si los hay.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::{env, fs};

/// Lo que va tras `cmd /d /c` y el archivo `a.bat`. Tras una línea `=== nombre` empieza otro
/// archivo.
const BATCHES: &[(&str, &str)] = &[
    // Lo que se enseña de cada orden.
    ("a", "echo uno\necho dos"),
    ("a", "@echo off\necho uno\n\necho dos\n"),
    ("a", "@echo off\necho uno\necho on\necho dos"),
    (
        "a",
        "@echo uno\n@echo dos & echo tres\necho uno & @echo dos",
    ),
    (
        "a",
        "echo   uno  >nul\nset X=1&&echo %X%\n(echo a\necho b)\nif 1==1 (echo si) else echo no",
    ),
    (
        "a",
        "for %%i in (1 2) do echo %%i\nfor %%i in (1 2) do @echo %%i",
    ),
    ("a", "rem uno dos\nrem\n:etiqueta\n:: nada\necho fin"),
    (
        "a",
        "if 1==2 echo no\nif not a==b (\n  echo uno\n  echo dos\n)\ncd sub\necho x",
    ),
    ("a", "prompt $g\necho uno\nprompt\ncd sub"),
    (
        "a",
        "call :x\ngoto fin\n:x\necho x\nexit /b\n:fin\necho fin",
    ),
    ("a", "echo uno | yo lee\nyo codigo 3 || echo tres"),
    ("a", "setlocal\nset A=1\nendlocal\nshift\npause<nul"),
    ("a & echo", "@echo off"),
    ("a & echo b", "@echo off\necho a"),
    ("echo off & a & echo", "echo uno\necho"),
    (
        "a",
        "@echo off\ncall b\necho sigue\n=== b.bat\necho on\necho b",
    ),
    ("a", "@call b\necho sigue\n=== b.bat\n@echo off\necho b"),
    // Los argumentos.
    ("a uno dos", "@echo [%0] [%1] [%2] [%3] [%*]"),
    (
        "A.BAT uno",
        "@echo [%0] [%~0] [%~n0] [%~x0] [%~dpnx0] [%~f0]",
    ),
    ("\"a.bat\" uno", "@echo [%0] [%~0] [%~nx0] [%~dp0]"),
    (".\\a uno", "@echo [%0] [%~0] [%~nx0] [%~dp0]"),
    ("a \"uno dos\" tres", "@echo [%1] [%~1] [%2] [%*]"),
    (
        "a uno,dos;tres=cuatro  cinco",
        "@echo [%1] [%2] [%3] [%4] [%5] [%6] [%*]",
    ),
    ("a   uno   dos  ", "@echo [%1] [%2] [%*]"),
    (
        "a 1 2 3 4 5 6 7 8 9 10 11",
        "@echo %1 %9 %10\n@shift\n@echo %0 %1 %9 [%*]",
    ),
    (
        "a 1 2 3 4",
        "@echo off\nshift /2\necho %0 %1 %2 %3 [%4]\nshift\necho %0 %1 %~f0\nshift /9\nshift /x\necho %errorlevel%",
    ),
    (
        "a sub\\con espacio.txt",
        "@echo [%~n1] [%~x1] [%~dp1] [%~f1] [%~z1]",
    ),
    (
        "a \"sub\\con espacio.txt\"",
        "@echo [%~n1] [%~x1] [%~nx1] [%~z1]",
    ),
    ("a yo.exe", "@echo [%~$PATH:1] [%~nx$PATH:1]"),
    ("a", "@echo [%~1] [%~dp1] [%~nx9]"),
    ("a /x/y:z", "@echo [%1] [%2]"),
    ("a/x", "@echo [%0] [%1] [%*]"),
    ("a.bat/x y", "@echo [%0] [%1] [%2] [%*]"),
    ("a a^&b \"c&d\"", "@echo [%2]"),
    ("a %UNO%", "@echo [%1]"),
    ("a 100%", "@echo [%1]"),
    ("a a\"b c\"d e", "@echo [%1] [%~1] [%2]"),
    ("a \"\" x", "@echo [%1] [%~1] [%2]"),
    ("a uno >nul", "@echo [%*]"),
    ("a (uno)", "@echo [%1]"),
    // Los signos `%`.
    ("a", "@echo 100%% %%UNO%% %UNO% %NADIE% fin"),
    ("a", "@echo 100% uno"),
    ("a", "@echo uno% dos"),
    (
        "a",
        "@echo %NADIE:~1,2% %NADIE:a=b% %LARGA:~1,2% %LARGA:cd=X%",
    ),
    ("a", "@echo %LARGA:nada% x"),
    ("a", "@echo %LARGA:% x"),
    ("a", "@echo %UNO%%UNO% %%%UNO%%%"),
    ("a", "@echo %UNO %UNO%"),
    ("a", "@echo %1x% %*x%"),
    ("a", "@echo %~x fin\n@echo sigue"),
    ("a", "@rem %~\n@echo sigue"),
    ("a", "@echo off\n:: %~\necho sigue"),
    ("a", "@echo off\n@set 1x=mal\necho %1x%"),
    ("a", "@for %%i in (a.txt b) do @echo %%i %%~ni %%~xi"),
    ("a", "@for %i in (a) do @echo %i"),
    ("a", "@for /l %%i in (1,1,3) do @echo %%i%%"),
    (
        "a",
        "@for /f \"tokens=1,2\" %%a in (lista.txt) do @echo [%%a] [%%b]",
    ),
    (
        "a",
        "@for /f \"delims=\" %%a in ('echo %%UNO%%') do @echo [%%a]",
    ),
    ("a", "@for %%a in (1) do @for %%b in (2 3) do @echo %%a%%b"),
    // Bloques y líneas partidas.
    ("a", "@echo off\nset X=1\n(\nset X=2\necho %X%\n)\necho %X%"),
    (
        "a",
        "@echo off\nif 1==1 (\necho uno\n) else (\necho dos\n)\nif 1==2 (\necho uno\n) else if 2==2 (\necho dos\n) else (\necho tres\n)",
    ),
    ("a", "@echo uno ^\ndos\n@echo tres^\n  cuatro ^\ncinco"),
    ("a", "@echo off\necho uno ^\n\necho dos\necho fin^"),
    ("a", "@echo off\nrem uno ^\necho dos\nrem ^& (\necho tres"),
    (
        "a",
        "@echo off\nif 1==1 (\nrem nada )\n:: otra\necho uno\n)",
    ),
    ("a", "@echo off\nif 1==1 (\n:x\necho uno\n)"),
    ("a", "@echo off\n(\necho uno\n\n\necho dos\n\n)\necho tres"),
    (
        "a",
        "@echo off\nfor %%i in (\nuno\ndos\n) do (\necho %%i\n)",
    ),
    ("a", "@echo off\n(\necho uno\necho no"),
    ("a", "@echo off\necho uno\n)\necho dos\n) echo tres"),
    (
        "a",
        "@echo off\necho a\nif 1==1 (echo uno\necho dos) & echo tres\necho cuatro",
    ),
    (
        "a",
        "@echo off\n> r.txt (\necho uno\necho dos\n)\ntype r.txt\ndel r.txt",
    ),
    ("a", "   @echo off\n   ,;echo uno\n\t(echo dos)"),
    (
        "a",
        "@echo off\necho uno&&echo dos||echo tres\nyo codigo 2&&echo dos||echo tres %errorlevel%",
    ),
    // Errores de escritura.
    ("a & echo tras", "@echo off\necho uno\nif 1==\necho dos"),
    (
        "a || echo mal",
        "@echo off\necho uno & & echo dos\necho tres",
    ),
    ("a", "@echo off\ncall b\necho tras\n=== b.bat\nif (\necho b"),
    ("a", "@echo off\nno-existe\necho %errorlevel%"),
    // Etiquetas.
    (
        "a",
        "@echo off\ngoto dos\n:uno\necho uno\ngoto fin\n:dos\necho dos\ngoto uno\n:fin\necho fin",
    ),
    (
        "a",
        "@echo off\ngoto:dos\n:dos\necho a\ngoto :Tres sobra\n:tres\necho b\ngoto=cuatro\n  : cuatro\necho c",
    ),
    ("a & echo tras", "@echo off\ngoto nada\necho no"),
    ("a", "@echo off\ngoto\necho no"),
    (
        "a & echo tras",
        "@echo off\necho uno & goto :eof & echo no\necho no",
    ),
    (
        "a",
        "@echo off\nfor %%i in (1 2 3) do (\necho %%i\nif %%i==2 goto x\n)\necho no\n:x\necho x",
    ),
    (
        "a",
        "@echo off\nset L=dos\ngoto %L%\n:uno\necho no\n:dos\necho si",
    ),
    (
        "a",
        "@echo off\ngoto a\n:ab\necho ab\n:a+b\necho a+b\n:a\necho a",
    ),
    (
        "a",
        "@echo off\ngoto x\n:x&echo pegado\n:x echo otro\necho fin",
    ),
    (
        "a",
        "@echo off\nset N=0\n:otra\nset /a N+=1\nif %N% lss 5 goto otra\necho %N%",
    ),
    (
        "a",
        "@echo off\nset N=\n:x\nset N=%N%i\nif %N%==i goto x\necho uno\nif %N%==ii goto x\necho %N%",
    ),
    ("a", "@echo off\ngoto x\n:x:y\necho uno\n:x\necho dos"),
    ("a", "@echo off\ngoto eof\necho no\n:eof\necho si"),
    ("goto x & echo tras", "@echo off"),
    // `call`.
    (
        "a uno",
        "@echo off\ncall :x dos \"tres 3\"\necho %0 %1\ngoto :eof\n:x\necho %0 %1 %~2 [%*] %~nx0\nexit /b 5",
    ),
    (
        "a",
        "@echo off\ncall :x\necho %errorlevel%\ncall :x || echo mal\ncall :x && echo bien\nexit /b\n:x\nexit /b 5",
    ),
    (
        "a",
        "@echo off\ncall :nada\necho %errorlevel%\ncall:x\nexit /b\n:x\necho x",
    ),
    (
        "a",
        "@echo off\ncall b uno\necho tras %errorlevel%\ncall b.bat dos\n=== b.bat\necho b %1 %~n0\nexit /b 3",
    ),
    ("a", "@echo off\nb uno\necho no\n=== b.bat\necho b %1"),
    (
        "a & echo tras",
        "@echo off\nb & echo sigue\necho no\n=== b.bat\necho b",
    ),
    (
        "a",
        "@echo off\ncall :x\necho tras\nexit /b\n:x\nb\necho no\n=== b.bat\necho b",
    ),
    (
        "a",
        "@echo off\nset V=uno\nset N=V\ncall echo %%%N%%%\ncall set W=%%%N%%%2\necho %W%",
    ),
    ("a 1 2", "@echo off\nset N=2\ncall echo %%%N%% %%1"),
    (
        "a",
        "@echo off\nset N=3\ncall :r\nexit /b\n:r\nif %N%==0 exit /b\necho %N%\nset /a N-=1\ncall :r\necho sale",
    ),
    (
        "a",
        "@echo off\ncall :x \"a^b\" a^^b\nexit /b\n:x\necho %1 %2",
    ),
    (
        "a",
        "@echo off\n(call :x) > r.txt\ntype r.txt\ndel r.txt\ncall :x >nul\nexit /b\n:x\necho x",
    ),
    (
        "a",
        "@echo off\ncall :x\necho %1 [%*]\nexit /b\n:x\nshift\necho [%1]",
    ),
    (
        "a",
        "@echo off\nfor %%i in (1 2) do call :x %%i\nexit /b\n:x\necho x %1\ngoto :eof",
    ),
    (
        "a",
        "@echo off\nfor /f %%i in ('b.bat') do echo [%%i]\n=== b.bat\n@echo uno\n@echo dos",
    ),
    (
        "a",
        "@echo off\nb | yo lee\n=== b.bat\n@echo uno\n@exit /b 4",
    ),
    ("a", "@echo off\ncall :x | yo lee\nexit /b\n:x\necho x"),
    (
        "a",
        "@echo off\nset P=b.bat\ncall %P% & echo tras\n=== b.bat\necho b",
    ),
    ("call a & echo tras", "@echo uno"),
    ("call :x & echo tras", "@echo uno"),
    // Códigos.
    ("a", "@exit /b 7"),
    ("a", "@exit 7"),
    ("a & echo tras", "@exit 7"),
    ("a & echo tras", "@exit /b 7"),
    ("a || echo mal", "@exit /b 7"),
    ("a && echo bien", "@exit /b 7"),
    ("call a || echo mal", "@exit /b 7"),
    ("(a) || echo mal", "@yo codigo 7"),
    ("a || echo mal", "@yo codigo 7"),
    ("a", "@yo codigo 7"),
    ("a", "@yo codigo 7\n@echo a"),
    ("a", "@yo codigo 7\n@exit /b"),
    ("a", "@yo codigo 7\n@rem nada"),
    ("a", "@yo codigo 7\n@set X=1"),
    ("a", "@yo codigo 7\n@goto :eof"),
    (
        "a",
        "@yo codigo 7\n@setlocal\n@echo %errorlevel%\n@endlocal\n@echo %errorlevel%",
    ),
    (
        "a",
        "@yo codigo 7\n@setlocal enabledelayedexpansion\n@echo %errorlevel%\n@setlocal mal\n@echo %errorlevel%",
    ),
    (
        "a",
        "@yo codigo 7\n@shift\n@echo %errorlevel%\n@call :x\n@echo %errorlevel%\n@exit /b\n:x",
    ),
    (
        "a",
        "@yo codigo 7\n@call b\n@echo %errorlevel%\n=== b.bat\n@echo b",
    ),
    (
        "a",
        "@yo codigo 7\n@call b\n@echo %errorlevel%\n=== b.bat\n",
    ),
    (
        "b.cmd",
        "=== b.cmd\n@yo codigo 7\n@set X=1\n@echo %errorlevel%",
    ),
    (
        "b.cmd",
        "=== b.cmd\n@yo codigo 7\n@set /a X=1 >nul\n@echo %errorlevel%\n@yo codigo 7\n@path>nul\n@echo %errorlevel%\n@yo codigo 7\n@prompt $g\n@echo %errorlevel%",
    ),
    (
        "b.cmd",
        "=== b.cmd\n@yo codigo 7\n@echo a\n@echo %errorlevel%\n@cd .\n@echo %errorlevel%\n@call :x\n@echo %errorlevel%\n@exit /b\n:x",
    ),
    (
        "a",
        "@echo off\nif 1==2 echo x\nif errorlevel 1 echo no\nyo codigo 3\nif errorlevel 3 if not errorlevel 4 echo si",
    ),
    // `setlocal`.
    ("a & set X", "@echo off\nset X=1\nset XY=2"),
    (
        "a & set X & cd",
        "@echo off\nset X=1\nsetlocal\nset X=2\ncd sub\necho %X%",
    ),
    (
        "a",
        "@echo off\nset X=1\nsetlocal\nset X=2\ncd sub\nendlocal\necho %X% %cd%\nendlocal",
    ),
    (
        "a",
        "@echo off\nset X=1\ncall :x\necho %X%\nexit /b\n:x\nsetlocal\nset X=2\nexit /b",
    ),
    (
        "a",
        "@echo off\nsetlocal\nset X=1\ncall :x\nset X\nexit /b\n:x\nendlocal\necho [%X%]",
    ),
    (
        "a",
        "@echo off\nset X=1\nsetlocal EnableDelayedExpansion\nset X=2& echo %X% !X! !NADIE!.\necho hola! !uno\necho a^^b !X! ^!\nendlocal\necho !X!",
    ),
    (
        "a",
        "@echo off\nsetlocal enableextensions enabledelayedexpansion\nfor /l %%i in (1,1,3) do (\nset /a N+=%%i\necho !N!\n)\nsetlocal disabledelayedexpansion\necho !N!",
    ),
    (
        "a",
        "@echo off\nsetlocal enabledelayedexpansion\nset T=\nfor %%i in (a b) do set T=!T!%%i\necho !T! !T:~0,1! !T:a=x! !T:~0,1!!T:~1!",
    ),
    (
        "a",
        "@echo off\nsetlocal\nset X=dentro\nendlocal & set X=%X%\necho %X%",
    ),
    (
        "a",
        "setlocal enabledelayedexpansion\nset X=1\necho !X!\nif !X!==1 echo si",
    ),
    // Otras costumbres.
    ("a", "@echo off\necho.\necho(\necho.uno\necho:dos"),
    (
        "a",
        "@echo off\nset /p R=Pregunta: \necho [%R%]\nset /p S=\necho [%S%]",
    ),
    ("a", "@echo off\ncd /d %~dp0\npushd sub\ncd\npopd\ncd"),
    (
        "a",
        "@echo off\nif \"%~1\"==\"\" goto uso\necho no\n:uso\necho uso: %~nx0 archivo\nexit /b 1",
    ),
    (
        "a -v x",
        "@echo off\n:otra\nif \"%1\"==\"\" goto fin\nif /i \"%1\"==\"-V\" set VER=1\nshift\ngoto otra\n:fin\necho %VER%",
    ),
    ("a", "@echo off\necho echo nuevo>>a.bat\necho uno\n"),
    ("a", "@echo off\ndel a.bat\necho uno"),
    ("a", "@echo off\n(goto) 2>nul & echo a\necho no"),
    ("a", "@echo off\n(\ndel a.bat\necho uno\nexit /b 3\n)"),
    (
        "a",
        "@echo off\nsetlocal\nset \"PATH=%~dp0sub;%PATH%\"\nb\n=== sub\\b.bat\n@echo en sub %~dp0",
    ),
    (
        "sub\\b",
        "=== sub\\b.bat\n@echo %0 %~dp0\n@cd\n@cd sub\n@echo %~dp0 %~f0",
    ),
    (
        "a",
        "@echo off\nset \"X=a&b\"\necho \"%X%\"\nset X=c^&d\necho \"%X%\"",
    ),
    (
        "a",
        "@echo off\nif exist a.bat echo si\nif not exist nada echo no\nif defined UNO echo def",
    ),
    (
        "a",
        "@echo off\ncmd /d /c b 1 2\necho %errorlevel%\n=== b.bat\n@echo b %2\n@exit /b 6",
    ),
    (
        "a",
        "@echo off\nset X=%~n0\nfor %%a in (%*) do echo no\necho [%X%]\nfor %%a in (\"%~f0\") do echo %%~nxa",
    ),
    (
        "\"sub\\con espacio.bat\" \"a b\"",
        "=== sub\\con espacio.bat\n@echo [%0] [%~n0] [%~1]",
    ),
    (
        "\"\"sub\\con espacio.bat\" \"a b\"\"",
        "=== sub\\con espacio.bat\n@echo [%0] [%~n0] [%~1]",
    ),
    // Más formas de enseñar una orden.
    (
        "a",
        "(\necho uno\n)\nif 1==1 (\necho uno\n) else (\necho dos\n)",
    ),
    (
        "a",
        "(echo a & echo b\necho c)\n(\n(\necho a\necho b\n)\necho c\n)",
    ),
    (
        "a",
        "for %%i in (1 2) do (\necho %%i\necho x\n)\nfor %%i in (1) do (echo %%i)",
    ),
    (
        "a",
        "echo.\necho.uno\ncd.\ncd. >nul 2>&1\nver>nul\n>r.txt echo uno\n(echo a) >nul\ndel r.txt",
    ),
    (
        "a",
        "(\n:x\necho a\n\necho b\n)\nif 1==1 (\n@echo a\necho b\n)\n(\nrem a\necho b\n)",
    ),
    (
        "a",
        "echo a ^\nb\necho %%UNO%% ^& \"x\"\nyo.exe codigo 0\n\"yo\" codigo 0\nyo codigo 0 /x\nset /a 1+1\nset/a 1+1",
    ),
    (
        "a",
        "call echo a\nif defined UNO echo a\nif exist a.bat (echo si)\nif errorlevel 0 echo a\nif /i a==A echo b",
    ),
    (
        "a",
        "for /f \"delims=\" %%i in ('echo a') do echo %%i\nfor /l %%i in (1,1,2) do echo %%i",
    ),
    ("a", "@echo off\n(echo on\necho a)\necho b"),
    // Un `if` o un `for` sin paréntesis acaban con su línea.
    (
        "a",
        "@echo off\n(\nif 1==2 echo no\necho uno\nfor %%i in (1 2) do echo %%i\necho dos\n)",
    ),
    (
        "a",
        "@echo off\n(\nif 1==2 (echo no) else echo si\necho uno\nif 1==1 @echo a & echo b\n@echo c & echo d\necho e\n)",
    ),
    (
        "a",
        "(\nif 1==2 echo no\necho dos\n)\nfor %%i in (1) do @(echo a\necho b)\n(\necho uno &\necho dos\n)",
    ),
    (
        "a",
        "@echo off\nif 1==1 (\n  if 2==2 (\n    echo uno\n  ) else (\n    echo no\n  )\n  for %%i in (a b) do (\n    if %%i==a (\n      echo %%i\n    ) else echo otra\n    call :x %%i\n  )\n)\nexit /b\n:x\nif not \"%1\"==\"a\" (\n  echo x %1\n  exit /b\n)\necho fin %1",
    ),
    // Más signos `%` y `!`.
    (
        "a",
        "@echo %NADIE:uno dos\n@echo %UNO:~1 x\n@echo 50%: a\n@echo %UNO:n\n@echo %:x% a",
    ),
    (
        "a",
        "@echo %% %\n@echo %UNO:u=% %UNO:~-1% %UNO:~1,-1%\n@echo %UNO:~0%\n@echo %=x% a",
    ),
    (
        "a",
        "@setlocal enabledelayedexpansion\n@echo !NADIE:~1! b\n@echo !UNO:zz! b\n@echo !UNO:~1! !\n@echo !UNO:~1 b",
    ),
    // Más códigos y finales.
    ("a", ")"),
    ("a", ")\n@echo a"),
    ("a", "@yo codigo 7\n)\n@echo %errorlevel%"),
    ("a", "@yo codigo 7\n\n"),
    ("a", "@yo codigo 7\n:: x\n:y"),
    ("a", "@goto nada"),
    (
        "a",
        "@echo off\ncall b\necho tras %errorlevel%\n=== b.bat\ngoto nada",
    ),
    (
        "a",
        "@echo off\ncall b || echo mal\ncall :x\necho tras\nexit /b\n:x\ngoto nada\n=== b.bat\ngoto nada",
    ),
    ("a", "@echo off\ngoto nada & echo x\necho no"),
    ("a & echo tras", "@echo off\n(\necho a\n"),
    (
        "a",
        "@echo off\ncall\necho %errorlevel%\ncall :\necho %errorlevel%",
    ),
    ("a", "@echo off\nfor %%i in (4 5) do exit /b %%i\necho no"),
    (
        "a",
        "@echo off\nif 1==1 goto x & echo no\necho no\n:x\necho x",
    ),
    (
        "a",
        "@echo off\nshift /9\necho %errorlevel%\nshift /8\nshift /0\necho %0",
    ),
    (
        "a LISTA.TXT SUB\\..\\Lista.txt",
        "@echo %~nx1 %~f1 %~f2 %~dp2",
    ),
    ("a =x ,y, ", "@echo [%*] [%1] [%2]"),
    (
        "a",
        "@echo off\nfor %%i in (a b c d e f g h) do call :%%i\nexit /b\n:a(x\necho a\n:b|x\necho b\n:c^x\necho c\n:d<x\necho d\n:e.x\necho e\n:f\"x\necho f\n:g/x\necho g\n:h,x\necho h",
    ),
    (
        "a",
        "@echo off\ngoto x y\n:x z\necho a\ngoto :b\n:b:\necho b\ngoto c:\n:c\necho c\ngoto d+e\n:d\necho d",
    ),
    (
        "a",
        "@echo off\ncall :x\nexit /b\n:x\nb\necho no\n=== b.bat\necho no\nexit /b\n:x\necho en b %0 %~nx0",
    ),
];

fn run(call: &str, text: &str, root: &Path) {
    let _ = fs::remove_dir_all(root);
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::copy(env::current_exe().unwrap(), root.join("yo.exe")).unwrap();
    fs::write(
        root.join("lista.txt"),
        "a1 b1 c1\r\n;no\r\ncinco,seis siete\r\n",
    )
    .unwrap();
    fs::write(root.join(r"sub\con espacio.txt"), "hola").unwrap();
    let mut files = text.split("=== ");
    let first = files.next().unwrap_or_default();
    let others = files.filter_map(|file| file.split_once('\n'));
    for (name, text) in [("a.bat", first)].into_iter().chain(others) {
        fs::write(root.join(name), text.replace('\n', "\r\n")).unwrap();
    }
    // Con la ruta entera, como en `interprete.rs`.
    let program = env::var("INTERPRETE");
    let program = program.unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".to_owned());
    let mut command = Command::new(program);
    command
        .raw_arg(format!("/d /c {call}"))
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(b"respuesta\r\n");
    let output = child.wait_with_output().unwrap();
    let place = root.display().to_string();
    let shown = String::from_utf8_lossy(&output.stdout).replace(&place, "<aquí>");
    let errors = if output.stderr.is_empty() {
        ""
    } else {
        " +errores"
    };
    let code = output.status.code().unwrap();
    println!("{call} {text:?}\n    {code}{errors} {shown:?}");
}

/// Lo que hace cuando la llaman desde un `.bat`.
fn helper(order: &str) {
    match order {
        "codigo" => std::process::exit(env::args().nth(2).unwrap().parse().unwrap()),
        _ => {
            let text = std::io::read_to_string(std::io::stdin()).unwrap();
            println!("lee {text:?}");
        }
    }
}

fn main() {
    let own = env::current_exe().unwrap();
    if own.file_stem().unwrap() != "lotes" {
        helper(&env::args().nth(1).unwrap_or_default());
        return;
    }
    let root = env::temp_dir().join(format!("lotes-{}", std::process::id()));
    // SAFETY: todavía no hay más hilos.
    unsafe {
        // Con ella, Windows no busca en la carpeta actual.
        env::remove_var("NoDefaultCurrentDirectoryInExePath");
        for (name, value) in [
            ("UNO", "uno"),
            ("LARGA", "abcdefgh"),
            ("PATH", r"C:\Windows\System32"),
            ("PROMPT", "$P$G"),
        ] {
            env::set_var(name, value);
        }
    }
    // Con un número, se salta los primeros.
    let skipped = env::args().nth(1).and_then(|number| number.parse().ok());
    for (call, text) in &BATCHES[skipped.unwrap_or(0)..] {
        run(call, text, &root);
    }
    fs::remove_dir_all(&root).unwrap();
}
