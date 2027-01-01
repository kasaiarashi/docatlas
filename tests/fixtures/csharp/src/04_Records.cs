namespace Acme.Records;

/// <summary>Base record with a primary constructor.</summary>
public record Entity(
    /// <summary>Unique identifier.</summary>
    string Id);

/// <summary>Derived positional record class with explicit property override.</summary>
public sealed record User(string Id, string Name, int Level = 1) : Entity(Id), IComparable<User>
{
    /// <summary>Explicitly redeclared property.</summary>
    public string Name { get; set; } = Name;

    public int CompareTo(User? other) => 0;
}

/// <summary>Mutable record struct.</summary>
public record struct MutablePoint(int X, int Y);

/// <summary>Readonly record struct.</summary>
public readonly record struct FrozenPoint(double X, double Y);
