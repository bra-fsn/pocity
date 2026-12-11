from sim.mail import extract_token


def test_extracts_plain_link() -> None:
    body = "Sign in: http://localhost:8091/api/v1/auth/callback?token=abcDEF123_~\n"
    assert extract_token(body) == "abcDEF123_~"


def test_extracts_html_escaped_link() -> None:
    body = '<a href="http://edge/api/v1/auth/callback?token=tok%2E1&amp;x=1">go</a>'
    assert extract_token(body) == "tok%2E1"


def test_missing_token() -> None:
    assert extract_token("no link here") is None
