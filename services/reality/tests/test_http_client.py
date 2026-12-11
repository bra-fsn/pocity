from reality.http_client import retry_after


def test_retry_after_seconds_and_cap():
    assert retry_after("7") == 7.0
    assert retry_after("100000") == 120.0
    assert retry_after("-3") == 0.0


def test_retry_after_missing_or_garbage():
    assert retry_after(None) is None
    assert retry_after("soon") is None
