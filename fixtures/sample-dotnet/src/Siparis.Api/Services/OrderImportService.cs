using System.IO;
using System.Runtime.Serialization.Formatters.Binary;

namespace Siparis.Api.Services;

public class OrderImportService
{
    public object Import(Stream stream)
    {
        // Fixture: unsafe deserialization of untrusted input (DUY-NET-001).
        var formatter = new BinaryFormatter();
        return formatter.Deserialize(stream);
    }
}
