using System.Text.Json;

namespace Clean.Services;

public class SafeOrderService
{
    private static readonly JsonSerializerOptions Options = new() { MaxDepth = 64 };

    public Order? Load(string json) => JsonSerializer.Deserialize<Order>(json, Options);

    // Parameterized SQL: no string concatenation, no interpolation inside FromSqlRaw.
    public IActionResult Search(AppDbContext db, int customerId)
    {
        var orders = db.Orders
            .FromSqlInterpolated($"SELECT * FROM Orders WHERE CustomerId = {customerId}")
            .ToList();
        return Ok(orders);
    }
}
