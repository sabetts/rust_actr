; Similarity helper for the unit 5 one-hit blackjack model.

(defun 1hit-bj-number-sims (a b)
  (when (and (numberp a) (numberp b))
    (- (/ (abs (- a b)) (max a b)))))

(add-act-r-command "1hit-bj-number-sims" '1hit-bj-number-sims
                   "Similarity between numbers for 1-hit blackjack task.")
