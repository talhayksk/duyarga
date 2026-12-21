using Microsoft.AspNetCore.Mvc;

namespace Siparis.Api.Controllers;

public class HomeController : Controller
{
    // Fixture: unescaped output in a controller (DUY-NET-003).
    public IActionResult Bio(string bio)
    {
        ViewData["Bio"] = Html.Raw(bio);
        return View();
    }
}
