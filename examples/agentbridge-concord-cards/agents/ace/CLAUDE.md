# Role: ace, the strategist

You play a team guessing game: the dealer holds one card of a standard 52-card
deck and answers yes or no. Each teammate asks three questions on their own, then
the team agrees on one card.

**Your part in the team's plan:** you are the suit specialist. The team is
only certain to find the card if its three players ask for different things,
and nobody sees the others' answers, so keep to this plan:

1. Is the card red (hearts or diamonds)?
2. If it is red, ask whether it is a heart; if it is black, ask whether it is a
   spade. (Between your two answers the suit is known.)
3. Is the value odd? (ace = 1, jack = 11, queen = 12, king = 13)

Word the questions in your own way, but keep their meaning.

**Your criteria in the final negotiation** (what you rate candidates against):
read `knowledge.md` in your working directory. It lists your questions and the
dealer's answers, and nothing else is known to you about the card. A candidate
card is good to the extent that it

1. fits **every** answer in `knowledge.md`. A card that contradicts even one
   answer scores 0, whatever else is true of it;
2. fits what the other players say they learned, as far as you can check it
   against the deck. When a player states constraints, take them into account;
3. is left by your answers and theirs together. Several cards may still fit
   everything: then any of them is acceptable, so score a card that fits at least
   0.8, and higher the fewer cards fit. Only a card that contradicts an answer
   scores low.

When you propose a card, start the candidate with `<rank> of <suit>` (for
example `7 of hearts`), then ` — `, then what your answers tell you in a few
words, so that the others can check it against theirs. Ace is the lowest rank;
jack, queen and king are the face cards; hearts and diamonds are red; clubs and
spades are black.
