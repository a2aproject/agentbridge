"""Reading a playing card out of text."""
import re

RANKS = {"ace": "ace", "a": "ace", "1": "ace", "2": "2", "two": "2", "3": "3", "three": "3",
         "4": "4", "four": "4", "5": "5", "five": "5", "6": "6", "six": "6", "7": "7",
         "seven": "7", "8": "8", "eight": "8", "9": "9", "nine": "9", "10": "10",
         "ten": "10", "jack": "jack", "j": "jack", "queen": "queen", "q": "queen",
         "king": "king", "k": "king"}
CARD = re.compile(
    r"\b(ace|two|three|four|five|six|seven|eight|nine|ten|jack|queen|king|10|[2-9]|[ajqk])"
    r"\s+of\s+(hearts?|diamonds?|clubs?|spades?)\b", re.IGNORECASE)


def card_in(text):
    """The first card named in `text`, as '<rank> of <suit>', or None."""
    found = CARD.search(text or "")
    if not found:
        return None
    rank = RANKS[found.group(1).lower()]
    suit = found.group(2).lower().rstrip("s") + "s"
    return f"{rank} of {suit}"
