namespace Acme.Generics;

/// <summary>Non-generic result type.</summary>
public class Result
{
    public bool IsOk { get; }
}

/// <summary>Generic result carrying a payload.</summary>
public class Result<T> : Result
    where T : notnull
{
    public Result(T value) {}

    public T Value { get; }

    /// <summary>Maps the payload to another type.</summary>
    public Result<TOut> Map<TOut>(Func<T, TOut> selector)
        where TOut : notnull
    {
        throw new NotImplementedException();
    }
}

/// <summary>Covariant and contravariant converter interface.</summary>
public interface IConverter<in TIn, out TOut>
    where TIn : class
{
    TOut Convert(TIn input);
}

/// <summary>Outer generic type with a nested generic type.</summary>
public struct Pair<TKey, TValue>
{
    public TKey Key;
    public TValue Value;

    public class Entry<TMeta>
    {
        public Entry(TKey key, TMeta meta) {}
    }
}
