namespace Acme.Operators;

/// <summary>A 2D vector with arithmetic and conversion operators.</summary>
public readonly struct Vec2
{
    public readonly float X;
    public readonly float Y;

    public Vec2(float x, float y)
    {
        X = x;
        Y = y;
    }

    public static Vec2 operator -(Vec2 v) => new(-v.X, -v.Y);
    public static Vec2 operator +(Vec2 a, Vec2 b) => new(a.X + b.X, a.Y + b.Y);
    public static Vec2 operator checked +(Vec2 a, Vec2 b) => new(a.X + b.X, a.Y + b.Y);
    public static bool operator ==(Vec2 a, Vec2 b) => a.X == b.X && a.Y == b.Y;
    public static bool operator !=(Vec2 a, Vec2 b) => !(a == b);
    public static bool operator true(Vec2 v) => v.X != 0 || v.Y != 0;
    public static bool operator false(Vec2 v) => v.X == 0 && v.Y == 0;
    public static implicit operator string(Vec2 v) => $"{v.X},{v.Y}";
    public static explicit operator float(Vec2 v) => v.X;
}
