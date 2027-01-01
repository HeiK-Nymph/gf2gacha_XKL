using System;
using System.IO;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;

static class Records {
    [DllImport("gf2_probe.dll")]
    static extern int validate_record(byte[] id, byte[] bytes, UIntPtr size);

    static void Check(string path) {
        if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
            throw new IOException("请使用本地文件夹，不能使用链接。");
    }

    static byte[] Read(string path, string uid) {
        Check(path);
        using (var f = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read)) {
            if (f.Length == 0 || f.Length > 16 * 1024 * 1024) throw new InvalidDataException();
            byte[] bytes = new byte[(int)f.Length];
            int offset = 0;
            while (offset < bytes.Length) {
                int count = f.Read(bytes,offset,bytes.Length-offset);
                if (count == 0) throw new EndOfStreamException();
                offset += count;
            }
            if (validate_record(Encoding.UTF8.GetBytes(uid+"\0"),bytes,(UIntPtr)bytes.Length) != 1)
                throw new InvalidDataException();
            return bytes;
        }
    }

    static string Hash(byte[] bytes) {
        using (var sha = SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-","");
    }

    // Publish only a complete verified file. File.Move never replaces another account.
    static string Commit(string temp, string uid, string hash) {
        if (Hash(Read(temp,uid)) != hash) throw new InvalidDataException();
        string dest = Path.Combine(Path.GetDirectoryName(temp),uid+".json");
        if (!File.Exists(dest)) {
            File.Move(temp,dest);
            return "new";
        }
        if (Hash(Read(dest,uid)) != hash) return "conflict";
        return "same";
    }

    public static string Recover(string target) {
        Check(target);
        int restored=0, skipped=0;
        foreach (var file in Directory.GetFiles(target,".xkl-*.part")) {
            var match = Regex.Match(Path.GetFileName(file),@"^\.xkl-([a-zA-Z0-9_-]{1,64})\.([0-9A-F]{64})\.[a-f0-9]{32}\.part$");
            if (!match.Success) continue;
            try {
                if (Commit(file,match.Groups[1].Value,match.Groups[2].Value) == "new") restored++;
                else skipped++;
            } catch (Exception) { skipped++; }
        }
        return restored == 0 ? "" :
            String.Format("恢复 {0} 个已校验账号。另有 {1} 个未完成或冲突的临时文件，已保留。可重新导入旧目录。",restored,skipped);
    }

    public static string Import(string source, string target) {
        Check(target);
        Check(source);
        foreach (string sub in new [] { @"_internal\records", "records" }) {
            var dir = Path.Combine(source,sub);
            if (Directory.Exists(dir)) {
                Check(Path.GetDirectoryName(dir));
                Check(dir);
                source = dir;
                break;
            }
        }
        int added=0, same=0, conflicts=0, failed=0;
        var notes = new StringBuilder();
        foreach (var path in Directory.GetFiles(source,"*.json")) {
            if (!String.Equals(Path.GetExtension(path),".json",StringComparison.OrdinalIgnoreCase)) continue;
            string uid = Path.GetFileNameWithoutExtension(path);
            string temp = null;
            try {
                var bytes = Read(path,uid);
                var hash = Hash(bytes);
                string dest = Path.Combine(target, uid+".json");
                if (File.Exists(dest)) {
                    if (Hash(Read(dest,uid)) == hash) same++;
                    else { conflicts++; if (notes.Length<300) notes.AppendLine("冲突："+uid); }
                    continue;
                }
                temp = Path.Combine(target,".xkl-"+uid+"."+hash+"."+Guid.NewGuid().ToString("N")+".part");
                using (var file = new FileStream(temp,FileMode.CreateNew,FileAccess.Write,FileShare.None)) {
                    file.Write(bytes,0,bytes.Length);
                    file.Flush(true);
                }
                string status = Commit(temp,uid,hash);
                if (status=="new") added++;
                else if (status=="same") same++;
                else conflicts++;
            } catch (Exception) {
                failed++;
                if (notes.Length<300) notes.AppendLine("无法导入："+uid);
            }
        }
        return String.Format("新增 {0}，已有 {1}，冲突 {2}，失败 {3}。\n不会覆盖已有账号。冲突记录保留在原目录。\n{4}",added,same,conflicts,failed,notes);
    }

    public static int Backup(string source, string output) {
        Check(source);
        int count=0;
        string stage=output+"."+Guid.NewGuid().ToString("N")+".tmp";
        bool created=false;
        try {
        using (var file=new FileStream(stage,FileMode.CreateNew,FileAccess.Write))
        using (var zip=new ZipArchive(file,ZipArchiveMode.Create)) {
            created=true;
            foreach (var path in Directory.GetFiles(source,"*.json")) {
                if (!String.Equals(Path.GetExtension(path),".json",StringComparison.OrdinalIgnoreCase)) continue;
                var bytes=Read(path,Path.GetFileNameWithoutExtension(path));
                using (var entry=zip.CreateEntry(Path.GetFileName(path)).Open())
                    entry.Write(bytes,0,bytes.Length);
                count++;
            }
        }
        if (count==0) throw new IOException("暂无可备份的记录。");
        File.Move(stage,output);
        return count;
        } finally { if (created && File.Exists(stage)) File.Delete(stage); }
    }
}
