using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text.RegularExpressions;

internal static class UpdateLauncher
{
    // Escape backslashes preceding quotes or the closing delimiter.
    static string Quote(string arg)
    {
        return "\"" + Regex.Replace(arg, @"(\\*)(""|$)", m =>
            new string('\\', 2 * m.Groups[1].Length) +
            (m.Groups[2].Length == 0 ? "" : "\\\"")) + "\"";
    }

    static int Main(string[] args)
    {
        var assembly = Assembly.GetExecutingAssembly();
        var root = Path.GetDirectoryName(assembly.Location);
        var temp = Path.Combine(Path.GetTempPath(), "gf2-update-" + Guid.NewGuid().ToString("N"));
        try
        {
            Directory.CreateDirectory(temp);
            using (var files = new StreamReader(assembly.GetManifestResourceStream("files")))
            {
                string name;
                while ((name = files.ReadLine()) != null)
                {
                    var dest = Path.Combine(temp, "_internal", name);
                    Directory.CreateDirectory(Path.GetDirectoryName(dest));
                    var source = Path.Combine(root, "_internal", name);
                    // Windows resolves API sets natively. Older packages ship fewer forwarders.
                    if (name.StartsWith("api-ms-win-", StringComparison.OrdinalIgnoreCase)
                        && !File.Exists(source)) continue;
                    File.Copy(source, dest);
                }
            }
            var worker = Path.Combine(temp, "update-worker.exe");
            // The main executable contains the updater and its Python modules.
            File.Copy(Path.Combine(root, "gf2gacha_XKL.exe"), worker);

            var start = new ProcessStartInfo(worker, "--update-worker " + string.Join(" ", args.Select(Quote))) {
                UseShellExecute = false, WorkingDirectory = temp
            };
            if (string.IsNullOrWhiteSpace(start.EnvironmentVariables["GF2XKL_APP_ROOT"]))
                start.EnvironmentVariables["GF2XKL_APP_ROOT"] = root;
            start.EnvironmentVariables["PYINSTALLER_RESET_ENVIRONMENT"] = "1";
            using (var process = Process.Start(start))
            {
                process.WaitForExit();
                return process.ExitCode;
            }
        }
        catch (Exception error)
        {
            Console.Error.WriteLine(error);
            return 1;
        }
        finally
        {
            try { if (Directory.Exists(temp)) Directory.Delete(temp, true); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }
}
