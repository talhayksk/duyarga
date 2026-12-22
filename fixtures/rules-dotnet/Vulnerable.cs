using System.Security.Cryptography;
using System.Text;
using Microsoft.AspNetCore.Mvc;

namespace RulesDotnet;

/// <summary>Fixture for #03: one positive case each for DUY-NET-004 and DUY-NET-005.</summary>
public class VulnerableController : Controller
{
    // DUY-NET-004: hard-coded cryptographic key material.
    public byte[] MakeKey()
    {
        using var aes = Aes.Create();
        aes.Key = Encoding.UTF8.GetBytes("0123456789abcdef0123456789abcdef");
        return aes.Key;
    }

    // DUY-NET-005: state-changing POST action without ValidateAntiForgeryToken.
    [HttpPost]
    public IActionResult Delete(int id) => Ok(id);
}
